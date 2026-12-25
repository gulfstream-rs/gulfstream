import { request, upload } from '../core/api.js';
import { config, mediaPage } from '../core/config.js';
import { query, renderPage } from '../core/dom.js';
import { formatBytes, formatPercent } from '../core/format.js';
import { html } from '../core/html.js';
import { submitForm } from '../components/dialog.js';
import { icon } from '../components/icon.js';
import { field, pageHeader, section, select } from '../components/ui.js';

const { api, features, limits, options } = config;
// Files are sent one after another so that a slow uplink finishes them in order.
const queue = [];
let sending = false;

const titleOf = (name) => name.replace(/\.[^.]+$/, '').replaceAll('_', ' ').trim() || name;

function addRow(entry) {
  const row = document.createElement('li');
  row.className = 'upload-row';
  const name = document.createElement('strong');
  name.textContent = entry.file.name;
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'button button-quiet';
  button.addEventListener('click', () => entry.onAction());
  const progress = document.createElement('progress');
  progress.max = 1;
  progress.value = 0;
  progress.setAttribute('aria-label', `Upload of ${entry.file.name}`);
  const status = document.createElement('small');
  row.append(name, button, progress, status);
  query('[data-uploads]').append(row);
  query('[data-queue]').hidden = false;
  Object.assign(entry, { row, name, button, progress, status });
}

function setState(entry, state, text, action, onAction) {
  entry.state = state;
  entry.row.dataset.state = state;
  entry.status.textContent = text;
  entry.button.hidden = !action;
  entry.button.textContent = action ?? '';
  entry.onAction = onAction;
}

function enqueue(entry) {
  setState(entry, 'waiting', `Waiting, ${formatBytes(entry.file.size)}`, 'Remove', () => {
    queue.splice(queue.indexOf(entry), 1);
    entry.row.remove();
  });
  queue.push(entry);
  sendNext();
}

async function sendNext() {
  if (sending) return;
  const entry = queue.shift();
  if (!entry) return;
  sending = true;
  const controller = new AbortController();
  const { file } = entry;
  setState(entry, 'sending', 'Starting…', 'Cancel', () => controller.abort());
  const body = new FormData();
  body.append('title', titleOf(file.name));
  body.append('visibility', entry.visibility);
  body.append('file', file, file.name);
  try {
    const created = await upload(api.media, body, {
      // The same key on a retry never creates the video twice.
      headers: { 'idempotency-key': entry.key },
      signal: controller.signal,
      onProgress: (sent, total) => {
        entry.progress.value = sent / total;
        entry.status.textContent = sent < total ? `${formatPercent(sent, total)} of ${formatBytes(total)}` : 'Checking the file…';
      },
    });
    entry.progress.value = 1;
    setState(entry, 'done', 'Uploaded. The video is being prepared for playback.', 'Open', () => window.location.assign(mediaPage(created.id)));
  } catch (error) {
    entry.progress.value = 0;
    setState(entry, 'failed', error.name === 'AbortError' ? 'Cancelled.' : error.message, 'Try again', () => enqueue(entry));
  }
  sending = false;
  sendNext();
}

function addFiles(files) {
  const visibility = query('[name="visibility"]').value;
  for (const file of files) {
    const entry = { file, visibility, key: newKey() };
    addRow(entry);
    if (file.size > limits.maximum_upload_bytes) setState(entry, 'failed', `Larger than the limit of ${formatBytes(limits.maximum_upload_bytes)}.`);
    else enqueue(entry);
  }
}

/** `crypto.randomUUID` is missing on plain HTTP, `getRandomValues` is not. */
function newKey() {
  return [...crypto.getRandomValues(new Uint8Array(16))].map((byte) => byte.toString(16).padStart(2, '0')).join('');
}

const visibilityField = () => field('Who can watch', select('visibility', options.media_visibilities, options.default_visibility, { label: (value) => ({ private: 'Private: only you', unlisted: 'Unlisted: anyone with the link', public: 'Public: everyone' })[value] ?? value }));

export default async function showUpload() {
  renderPage(html`<div class="page">
    ${pageHeader('Upload', { subtitle: 'Titles come from file names. Everything can be changed later.' })}
    <div class="columns columns-main">
      <section class="panel">
        ${visibilityField()}
        <label class="dropzone">${icon('upload')}<strong>Choose videos</strong><span>or drop them here</span><small>Up to ${formatBytes(limits.maximum_upload_bytes)} each</small><input type="file" accept="video/*,.mkv" multiple></label>
        <div data-queue hidden><ul class="uploads" data-uploads></ul></div>
      </section>
      ${features.remote_imports && section('Import from a link', html`<form class="form" data-import>
        ${field('Address of the video file', html`<input name="url" type="url" required placeholder="https://example.com/video.mp4" autocomplete="off">`, 'The server downloads the file itself.')}
        ${field('Title', html`<input name="title" autocomplete="off" maxlength="${limits.maximum_text_field_bytes}">`, 'Leave empty to use the file name.')}
        ${visibilityField()}
        <p class="form-error" role="alert" hidden></p>
        <button class="button button-primary" type="submit">Import video</button>
      </form>`)}
    </div>
  </div>`);

  const input = query('[type="file"]');
  input.addEventListener('change', () => {
    addFiles(input.files);
    input.value = '';
  });
  const zone = query('.dropzone');
  // A file dropped beside the zone must not replace the page.
  window.addEventListener('dragover', (event) => event.preventDefault());
  window.addEventListener('drop', (event) => event.preventDefault());
  zone.addEventListener('dragover', () => zone.classList.add('is-over'));
  zone.addEventListener('dragleave', () => zone.classList.remove('is-over'));
  zone.addEventListener('drop', (event) => {
    zone.classList.remove('is-over');
    addFiles(event.dataTransfer.files);
  });
  window.addEventListener('beforeunload', (event) => { if (sending) event.preventDefault(); });

  const form = query('[data-import]');
  let key = newKey();
  form?.addEventListener('input', () => { key = newKey(); });
  form?.addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(form, async (data) => {
      const json = { url: data.get('url'), visibility: data.get('visibility') };
      if (data.get('title').trim()) json.title = data.get('title').trim();
      const created = await request(api.media_imports, { method: 'POST', json, headers: { 'idempotency-key': key } });
      window.location.assign(mediaPage(created.id));
    });
  });
}

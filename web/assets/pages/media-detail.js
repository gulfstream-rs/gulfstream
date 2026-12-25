import { request } from '../core/api.js';
import { config, endpoint, watchPage, withQuery } from '../core/config.js';
import { copyText, labelize, onAction, query, queryAll, render, renderPage } from '../core/dom.js';
import { formatBytes, formatCompact, formatDateTime, formatDuration, formatMoney, formatPercent, formatRelative, formatWatchTime, isoDay } from '../core/format.js';
import { html } from '../core/html.js';
import { areaChart } from '../components/chart.js';
import { confirmAction, submitForm } from '../components/dialog.js';
import { attempt, notice, toast } from '../components/feedback.js';
import { icon } from '../components/icon.js';
import { isInProgress } from '../components/media.js';
import { autoRefresh } from '../components/refresh.js';
import { badge, copyField, emptyState, field, pageHeader, section, select, stats, table, toggle } from '../components/ui.js';

const REPORT_DAYS = 28;
const { api, routes, embed, limits, options, features } = config;
const id = decodeURIComponent(window.location.pathname.split('/').filter(Boolean).at(-1));
const url = endpoint(api.media_item_template, id);

const TABS = [['details', 'Details'], ['share', 'Share'], ['analytics', 'Analytics'], ['processing', 'Processing']];

function detailsTab(media) {
  return html`<div class="columns columns-main">
    <section class="panel"><form class="form" data-edit>
      ${field('Title', html`<input name="title" value="${media.title}" required maxlength="${limits.maximum_text_field_bytes}">`)}
      ${field('Description', html`<textarea name="description" rows="5" maxlength="${limits.maximum_text_field_bytes}">${media.description}</textarea>`)}
      ${field('Who can watch', select('visibility', options.media_visibilities, media.visibility))}
      ${config.monetization && toggle('ads_enabled', 'Show ads in this video', media.ads_enabled, 'Applies once you take part in the earnings program.')}
      <p class="form-error" role="alert" hidden></p>
      <div class="form-actions"><button class="button button-primary" type="submit">Save changes</button></div>
    </form></section>
    ${section('File', html`<dl class="details">
      <div><dt>Name</dt><dd>${media.source_filename}</dd></div>
      <div><dt>Length</dt><dd>${formatDuration(media.duration_ms)}</dd></div>
      ${media.width && html`<div><dt>Resolution</dt><dd>${media.width} × ${media.height}</dd></div>`}
      <div><dt>Original</dt><dd>${formatBytes(media.source_size_bytes)}</dd></div>
      <div><dt>Total storage</dt><dd>${formatBytes(media.storage_bytes)}</dd></div>
      ${media.variants.length > 0 && html`<div><dt>Qualities</dt><dd>${media.variants.map((variant) => variant.name).join(', ')}</dd></div>`}
      <div><dt>Uploaded</dt><dd>${formatDateTime(media.created_at)}</dd></div>
    </dl><button class="button button-quiet-danger" type="button" data-action="delete">${icon('trash')}Delete video</button>`)}
  </div>`;
}

function embedCode(media) {
  const frame = document.createElement('iframe');
  frame.setAttribute('src', media.embed_url);
  frame.title = media.title;
  // The content security policy allows styles set through properties only.
  frame.style.cssText = `width:100%;aspect-ratio:${media.width || embed.default_width}/${media.height || embed.default_height};border:0`;
  frame.setAttribute('allow', 'autoplay; fullscreen; picture-in-picture');
  frame.setAttribute('allowfullscreen', '');
  frame.setAttribute('loading', 'lazy');
  return frame.outerHTML;
}

function shareTab(media) {
  if (media.visibility === 'private') {
    return section('Private video', html`<p>Only you can watch it. A temporary link lets others in until it expires.</p>
      <div data-private-link><button class="button button-primary" type="button" data-action="private-link">${icon('link')}Create temporary link</button></div>
      <p class="muted">To embed the video or share it permanently, change who can watch it to “Unlisted” or “Public”.</p>`);
  }
  const code = embed.enabled && media.embed_url && embedCode(media);
  return section('Share', html`${copyField('Link', media.watch_url)}
    ${code ? html`${copyField('Embed code', code)}<p class="muted">Paste the code into your page. The player adapts to the available width.</p>` : html`<p class="muted">Embedding is turned off on this server.</p>`}
    <p><a href="${config.links.documentation}" target="_blank" rel="noopener">Player options and events</a></p>`);
}

async function analyticsTab(panel) {
  const range = { from: isoDay(1 - REPORT_DAYS), to: isoDay(), media_id: id };
  const [series, summary, earnings] = await Promise.all([
    request(withQuery(api.analytics_time_series, range)),
    request(withQuery(api.analytics_summary, range)),
    config.monetization ? request(withQuery(api.monetization_earnings, range)) : null,
  ]);
  const { totals } = summary;
  render(panel, section(`Last ${REPORT_DAYS} days`, html`<div class="chart-box" data-chart></div>${stats([
    { label: 'Views', value: formatCompact(totals.views) },
    { label: 'Watch time', value: formatWatchTime(totals.watch_time_ms) },
    { label: 'Average per play', value: formatDuration(totals.play_starts ? totals.watch_time_ms / totals.play_starts : 0) },
    { label: 'Watched to the end', value: formatPercent(totals.completed_views, totals.play_starts) },
    earnings?.totals.impressions > 0 && { label: 'Your earnings', value: formatMoney(earnings.totals.publisher_micros, earnings.currency) },
  ])}`, { actions: html`<a href="${withQuery(routes.analytics, { media_id: id })}">Full report</a>` }));
  areaChart(query('[data-chart]', panel), series.points.map((point) => ({ day: point.day, value: point.views })), { label: 'Views per day', format: formatCompact });
}

async function processingTab(panel) {
  const jobs = await request(endpoint(api.media_jobs_template, id));
  render(panel, section('Processing history', jobs.length ? table(jobs, [
    { label: 'Task', value: (job) => html`${labelize(job.kind)}${job.error_message && html`<small>${job.error_message}</small>`}` },
    { label: 'Status', value: (job) => badge(job.status) },
    { label: 'Attempts', value: (job) => `${job.attempts} of ${job.maximum_attempts}` },
    { label: 'Updated', value: (job) => formatRelative(job.updated_at) },
  ]) : html`<p class="muted">Nothing has been processed yet.</p>`));
}

export default async function showMedia() {
  let media = await request(url);
  let tab = TABS.some(([name]) => name === window.location.hash.slice(1)) ? window.location.hash.slice(1) : 'details';

  const showTab = async () => {
    queryAll('[role="tab"]').forEach((button) => {
      const selected = button.dataset.tab === tab;
      button.setAttribute('aria-selected', selected);
      button.tabIndex = selected ? 0 : -1;
    });
    const panel = query('[role="tabpanel"]');
    panel.setAttribute('aria-labelledby', `tab-${tab}`);
    if (tab === 'details') render(panel, detailsTab(media));
    if (tab === 'share') render(panel, shareTab(media));
    try {
      if (tab === 'analytics') await analyticsTab(panel);
      if (tab === 'processing') await processingTab(panel);
    } catch (error) {
      render(panel, notice(error.message, 'bad'));
    }
    query('[data-edit]')?.addEventListener('submit', save);
  };

  const show = async () => {
    const canRetry = media.status === 'failed' && features.transcoding;
    renderPage(html`<div class="page">
      ${pageHeader(media.title, { back: { href: routes.media, label: 'Library' }, subtitle: html`${badge(media.status)} ${badge('visibility', labelize(media.visibility))}`, actions: media.status === 'ready' && html`<a class="button" href="${watchPage(id)}" target="_blank" rel="noopener">${icon('external')}Watch page</a>` })}
      ${media.status === 'ready' && html`<div class="player-frame"><iframe src="${watchPage(id)}" title="Preview of ${media.title}" allow="autoplay; fullscreen; picture-in-picture" loading="lazy"></iframe></div>`}
      ${isInProgress(media) && notice(html`<strong>${media.status === 'deleting' ? 'The video is being deleted.' : 'The video is being prepared.'}</strong><br>This page updates by itself. You can leave it at any time.`)}
      ${media.status === 'failed' && notice(html`<strong>Processing failed.</strong><br>${media.error_message}${canRetry && html`<p><button class="button" type="button" data-action="retry">${icon('retry')}Try again</button></p>`}`, 'bad')}
      <div class="tabs" role="tablist" aria-label="Video">${TABS.map(([name, label]) => html`<button type="button" role="tab" id="tab-${name}" data-tab="${name}" data-action="tab" aria-controls="tab-panel">${label}</button>`)}</div>
      <div class="tab-panel" role="tabpanel" id="tab-panel"></div>
    </div>`, media.title);
    await showTab();
  };

  const save = (event) => {
    event.preventDefault();
    submitForm(event.target, async (data) => {
      const json = { title: data.get('title'), description: data.get('description'), visibility: data.get('visibility') };
      if (config.monetization) json.ads_enabled = data.has('ads_enabled');
      const visibilityChanged = json.visibility !== media.visibility;
      media = await request(url, { method: 'PATCH', json });
      toast('Changes saved.', 'ok');
      query('.page-title h1').textContent = media.title;
      // The preview only has to reload when the way of access changed.
      if (visibilityChanged) await show();
    });
  };

  const app = query('#app');
  onAction(app, {
    tab: (button) => {
      tab = button.dataset.tab;
      window.history.replaceState(null, '', `#${tab}`);
      showTab();
    },
    copy: async (button) => toast(await copyText(button.dataset.value) ? 'Copied.' : 'Copying is blocked. Select the text and copy it.'),
    retry: (button) => attempt(button, async () => {
      await request(endpoint(api.media_retry_template, id), { method: 'POST' });
      media = await request(url);
      await show();
    }),
    'private-link': (button) => attempt(button, async () => {
      const token = await request(endpoint(api.media_playback_token_template, id), { method: 'POST' });
      render(query('[data-private-link]'), html`${copyField('Temporary link', token.watch_url)}<p class="muted">Works until ${formatDateTime(Date.now() + token.expires_in_seconds * 1000)}.</p>`);
    }),
    delete: async (button) => {
      if (!await confirmAction('Delete video?', `“${media.title}” and all its files will be deleted for good. Links and embeds stop working.`, 'Delete video')) return;
      if (await attempt(button, () => request(url, { method: 'DELETE' }))) window.location.assign(routes.media);
    },
  });
  app.addEventListener('keydown', (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step || event.target.getAttribute('role') !== 'tab') return;
    const buttons = queryAll('[role="tab"]');
    const next = buttons[(buttons.indexOf(event.target) + step + buttons.length) % buttons.length];
    next.focus();
    next.click();
  });

  if (media.status === 'deleted') {
    renderPage(html`<div class="page">${emptyState('trash', 'This video was deleted', 'Its files are gone from the server.', html`<a class="button" href="${routes.media}">Open library</a>`)}</div>`);
    return;
  }
  await show();
  if (isInProgress(media)) {
    autoRefresh(async () => {
      if (!isInProgress(media)) return;
      const next = await request(url);
      const changed = next.status !== media.status;
      media = next;
      if (changed) await show();
    }, config.presentation.jobs_refresh_seconds);
  }
}

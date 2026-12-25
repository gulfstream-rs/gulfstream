import { query } from '../core/dom.js';
import { html } from '../core/html.js';
import { icon } from './icon.js';

const TOAST_MS = 5000;

export function toast(message, tone = 'info') {
  const element = document.createElement('p');
  element.className = 'toast';
  element.dataset.tone = tone;
  element.textContent = message;
  query('#toasts').append(element);
  window.setTimeout(() => element.remove(), TOAST_MS);
}

/** Disables a button while `action` runs. */
export async function withBusy(button, action) {
  button.disabled = true;
  button.setAttribute('aria-busy', 'true');
  try {
    return await action();
  } finally {
    button.disabled = false;
    button.removeAttribute('aria-busy');
  }
}

/** Runs a button action and reports a failure as a toast. */
export async function attempt(button, action) {
  try {
    await withBusy(button, action);
    return true;
  } catch (error) {
    toast(error.message, 'bad');
    return false;
  }
}

export function notice(content, tone = 'info') {
  return html`<div class="notice" data-tone="${tone}"${tone === 'bad' && html` role="alert"`}>${icon(tone === 'info' ? 'info' : tone === 'ok' ? 'check' : 'alert')}<div>${content}</div></div>`;
}

export function errorState(error) {
  return html`<section class="empty">${icon('alert')}<h2>This page could not be loaded</h2><p>${error.message}</p>${error.requestId && html`<small>Request ${error.requestId}</small>`}<button class="button" type="button" data-reload>Try again</button></section>`;
}

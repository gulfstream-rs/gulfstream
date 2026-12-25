import { withQuery, config } from '../core/config.js';
import { labelize } from '../core/dom.js';
import { formatNumber } from '../core/format.js';
import { html } from '../core/html.js';
import { icon } from './icon.js';

const TONES = {
  ok: ['ready', 'succeeded', 'active', 'approved', 'paid'],
  bad: ['failed', 'suspended', 'rejected', 'cancelled'],
  warn: ['queued', 'importing', 'processing', 'running', 'pending', 'requested', 'deleting', 'paused'],
};
const LABELS = { disabled: 'Not enrolled' };

export function badge(status, label = LABELS[status] ?? labelize(status)) {
  const tone = Object.keys(TONES).find((name) => TONES[name].includes(status)) ?? 'plain';
  return html`<span class="badge" data-tone="${tone}">${label}</span>`;
}

export function pageHeader(title, { subtitle, actions, back } = {}) {
  return html`<header class="page-header">
    ${back && html`<a class="back" href="${back.href}">${icon('back')}${back.label}</a>`}
    <div class="page-title"><h1>${title}</h1>${subtitle && html`<p>${subtitle}</p>`}</div>
    ${actions && html`<div class="page-actions">${actions}</div>`}
  </header>`;
}

export function section(title, body, { actions, id } = {}) {
  return html`<section class="panel"${id && html` id="${id}"`}>
    <header class="panel-header"><h2>${title}</h2>${actions}</header>
    ${body}
  </section>`;
}

export function stats(items) {
  return html`<dl class="stats">${items.filter(Boolean).map(({ label, value, detail }) => html`<div><dt>${label}</dt><dd>${value}</dd>${detail && html`<small>${detail}</small>`}</div>`)}</dl>`;
}

export function emptyState(iconName, title, text, action) {
  return html`<div class="empty">${icon(iconName)}<h2>${title}</h2><p>${text}</p>${action}</div>`;
}

/**
 * Table that becomes a list of labeled rows on phones.
 * Columns: `{ label, value: (row) => content, numeric? }`; the first one is the row title.
 */
export function table(rows, columns) {
  return html`<table class="table">
    <thead><tr>${columns.map((column) => html`<th scope="col"${column.numeric && html` class="numeric"`}>${column.label}</th>`)}</tr></thead>
    <tbody>${rows.map((row) => html`<tr>${columns.map((column) => html`<td data-label="${column.label}"${column.numeric && html` class="numeric"`}><div>${column.value(row)}</div></td>`)}</tr>`)}</tbody>
  </table>`;
}

/** Ranking with proportional bars. */
export function ranking(items, { value, format = formatNumber, label, detail }) {
  const maximum = Math.max(1, ...items.map(value));
  return html`<ol class="ranking">${items.map((entry) => html`<li>
    <span class="ranking-label">${label(entry)}</span><strong>${format(value(entry))}</strong>
    <progress value="${value(entry)}" max="${maximum}" aria-hidden="true"></progress>
    ${detail && html`<small>${detail(entry)}</small>`}
  </li>`)}</ol>`;
}

export function field(label, control, hint) {
  return html`<label class="field"><span>${label}</span>${control}${hint && html`<small>${hint}</small>`}</label>`;
}

export function select(name, values, selected, { label = labelize, attributes } = {}) {
  return html`<select name="${name}"${attributes}>${values.map((value) => html`<option value="${value}"${value === selected && html` selected`}>${label(value)}</option>`)}</select>`;
}

export function toggle(name, label, checked, hint) {
  return html`<label class="toggle"><span><b>${label}</b>${hint && html`<small>${hint}</small>`}</span><input type="checkbox" role="switch" name="${name}"${checked && html` checked`}></label>`;
}

export function copyField(label, value) {
  return html`<div class="field"><span>${label}</span><div class="copy-field"><input value="${value}" readonly aria-label="${label}"><button class="button" type="button" data-action="copy" data-value="${value}">${icon('copy')}Copy</button></div></div>`;
}

/** Filter links that keep the other query parameters. */
export function chips(name, values, current, { label = labelize, parameters = {}, all = 'All' } = {}) {
  const href = (value) => withQuery(window.location.pathname, { ...parameters, [name]: value, page: null });
  return html`<nav class="chips" aria-label="${labelize(name)}">${[null, ...values].map((value) => html`<a href="${href(value)}"${value === (current ?? null) && html` aria-current="true"`}>${value === null ? all : label(value)}</a>`)}</nav>`;
}

export function pagination(result, parameters) {
  if (result.total === 0) return null;
  const href = (page) => withQuery(window.location.pathname, { ...parameters, page: page > 1 ? page : null });
  const step = (page, label, iconName, enabled) => (enabled
    ? html`<a class="icon-button" href="${href(page)}" aria-label="${label}">${icon(iconName)}</a>`
    : html`<span class="icon-button" aria-hidden="true">${icon(iconName)}</span>`);
  const first = (result.page - 1) * result.page_size + 1;
  return html`<nav class="pagination" aria-label="Pages">
    <span>${formatNumber(first)}–${formatNumber(first + result.items.length - 1)} of ${formatNumber(result.total)}</span>
    <label>Per page ${select('page_size', [...new Set([...config.presentation.page_size_options, result.page_size])].sort((a, b) => a - b), result.page_size, { label: String, attributes: html` data-page-size` })}</label>
    ${step(result.page - 1, 'Previous page', 'back', result.page > 1)}${step(result.page + 1, 'Next page', 'next', result.page < result.total_pages)}
  </nav>`;
}

/** Applies a changed page size. Call once per page with a pagination. */
export function bindPageSize(parameters) {
  document.querySelector('[data-page-size]')?.addEventListener('change', (event) => {
    window.location.assign(withQuery(window.location.pathname, { ...parameters, page: null, page_size: event.target.value }));
  });
}

/** Reads known parameters of the address, ignoring empty ones. */
export function readParameters(...names) {
  const search = new URLSearchParams(window.location.search);
  return Object.fromEntries(names.map((name) => [name, search.get(name) || null]));
}

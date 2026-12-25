import { html } from '../core/html.js';
import { config, withQuery } from '../core/config.js';
import { isoDay } from '../core/format.js';

const PRESETS = [7, 28, 90, 365].filter((days) => days <= config.limits.maximum_reporting_days);
const DEFAULT_DAYS = 28;

/** Reporting period of the address: a preset (`days`) or explicit `from` and `to`. */
export function readPeriod() {
  const search = new URLSearchParams(window.location.search);
  const from = search.get('from');
  const to = search.get('to');
  if (from && to) return { from, to, days: null };
  const requested = Number(search.get('days'));
  const days = PRESETS.includes(requested) ? requested : DEFAULT_DAYS;
  return { from: isoDay(1 - days), to: isoDay(), days };
}

/** Preset links and a custom range. `parameters` are kept in the address. */
export function periodPicker(period, parameters = {}) {
  const path = window.location.pathname;
  return html`<div class="toolbar">
    <nav class="chips" aria-label="Period">${PRESETS.map((days) => html`<a href="${withQuery(path, { ...parameters, days })}"${days === period.days && html` aria-current="true"`}>${days === 365 ? 'Year' : `${days} days`}</a>`)}<button type="button" data-action="period" aria-pressed="${period.days === null}">Custom</button></nav>
  </div>`;
}

export function periodFields(period) {
  return html`<div class="form-row">
    <label class="field"><span>From</span><input type="date" name="from" value="${period.from}" max="${isoDay()}" required></label>
    <label class="field"><span>To</span><input type="date" name="to" value="${period.to}" max="${isoDay()}" required></label>
  </div><p class="muted">Days start at 00:00 UTC.</p>`;
}

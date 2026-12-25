import { request } from '../core/api.js';
import { config, mediaPage, withQuery } from '../core/config.js';
import { labelize, onAction, query, renderPage } from '../core/dom.js';
import { MICROS, countryName, formatCompact, formatCount, formatDate, formatMoney, formatPercent, parseMoney } from '../core/format.js';
import { html } from '../core/html.js';
import { areaChart } from '../components/chart.js';
import { formDialog, submitForm } from '../components/dialog.js';
import { notice, toast } from '../components/feedback.js';
import { icon } from '../components/icon.js';
import { periodFields, periodPicker, readPeriod } from '../components/report.js';
import { badge, bindPageSize, emptyState, field, pageHeader, pagination, ranking, readParameters, section, select, stats, table } from '../components/ui.js';

const ROWS = 10;
const { api, routes } = config;

function introduction(profile) {
  const { program, revenue_share_bps: share, status } = profile;
  renderPage(html`<div class="page">
    ${pageHeader('Earnings', { subtitle: 'Show ads in your videos and share the revenue.' })}
    ${status === 'pending' && notice(html`<strong>Your application is being reviewed.</strong><br>Ads start as soon as an administrator approves it.`)}
    ${status === 'rejected' && notice(html`<strong>Your application was declined.</strong><br>Contact the administrator of this server if you have questions.`, 'warn')}
    <div class="columns">
      ${section('How it works', html`<ol class="steps">
        <li><h3>You keep ${share / 100}%</h3><p>of what advertisers pay for ads viewers actually see in your videos.</p></li>
        <li><h3>Earnings become available after ${program.hold_days} days</h3><p>The hold leaves time to remove invalid traffic.</p></li>
        <li><h3>Request a payout from ${formatMoney(program.minimum_payout_micros, program.currency)}</h3><p>Paid by ${program.payout_methods.map(labelize).join(', ')}.</p></li>
      </ol>`)}
      ${status === 'disabled' && section('Join the program', html`<form class="form" data-apply>
        <p class="muted">Views of your own videos while you are signed in never count. Do not ask viewers to click ads, and do not generate artificial views.</p>
        <label class="check"><input type="checkbox" name="accept_terms" required><span>I accept the ${program.terms_url ? html`<a href="${program.terms_url}" target="_blank" rel="noopener">program terms</a>` : 'program terms'}</span></label>
        <p class="form-error" role="alert" hidden></p>
        <button class="button button-primary" type="submit">Apply</button>
      </form>`)}
    </div>
  </div>`);
  const form = query('[data-apply]');
  form?.addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(form, async () => {
      await request(api.monetization_application, { method: 'POST', json: { accept_terms: true } });
      await showMonetization();
    });
  });
}

let bound = false;
let current = null;

export default async function showMonetization() {
  const profile = await request(api.monetization);
  const { balance, program, payout_destination: destination } = profile;
  const parameters = readParameters('page', 'page_size', 'days', 'from', 'to');
  const [payouts, adjustments] = await Promise.all([
    request(withQuery(api.monetization_payouts, { page: parameters.page, page_size: parameters.page_size })),
    request(api.monetization_adjustments),
  ]);
  const hasHistory = balance.earned_micros > 0 || payouts.total > 0 || adjustments.length > 0;
  if (profile.status !== 'approved' && !hasHistory) {
    introduction(profile);
    return;
  }

  const period = readPeriod();
  const range = { from: period.from, to: period.to };
  const [report, byMedia, byCountry] = await Promise.all([
    request(withQuery(api.monetization_earnings, range)),
    request(withQuery(api.monetization_earnings_breakdown, { ...range, dimension: 'media', limit: ROWS })),
    request(withQuery(api.monetization_earnings_breakdown, { ...range, dimension: 'country', limit: ROWS })),
  ]);
  const money = (micros, digits) => formatMoney(micros, program.currency, digits);
  const { totals } = report;
  const approved = profile.status === 'approved';
  const canRequest = approved && destination && balance.requested_micros === 0 && balance.available_micros >= program.minimum_payout_micros;
  const hint = balance.requested_micros > 0
    ? `A payout of ${money(balance.requested_micros)} is being processed.`
    : !destination ? 'Add a payout method to withdraw your earnings.'
      : balance.available_micros < program.minimum_payout_micros ? `Payouts start at ${money(program.minimum_payout_micros)}.` : null;

  renderPage(html`<div class="page">
    ${pageHeader('Earnings', { subtitle: `You keep ${profile.revenue_share_bps / 100}% of the ad revenue of your videos.` })}
    ${!approved && notice(html`<strong>Ads are currently off for your account.</strong><br>Status: ${profile.status === 'disabled' ? 'not enrolled' : profile.status}. Payouts need an approved account; contact the administrator of this server.`, 'warn')}
    <div class="columns">
      <section class="panel">
        <dl class="balance"><dt>Available now</dt><dd>${money(balance.available_micros)}</dd></dl>
        ${stats([{ label: `On hold for ${program.hold_days} days`, value: money(balance.pending_micros) }, { label: 'Paid out', value: money(balance.paid_micros) }, balance.adjustments_micros !== 0 && { label: 'Adjustments', value: money(balance.adjustments_micros) }])}
        ${approved && hint && html`<p class="muted">${hint}</p>`}
        ${canRequest && html`<button class="button button-primary" type="button" data-action="payout">${icon('payout')}Request payout</button>`}
      </section>
      ${section('Payout method', destination
        ? html`<dl class="details"><div><dt>Method</dt><dd>${labelize(destination.method)}</dd></div><div><dt>Details</dt><dd>${destination.details}</dd></div></dl>`
        : html`<p class="muted">Tell the administrator where to send your earnings.</p>`, { actions: html`<button class="button ${destination ? '' : 'button-primary'}" type="button" data-action="method">${destination ? 'Change' : 'Add method'}</button>` })}
    </div>
    ${periodPicker(period)}
    ${section('Earnings per day', html`<div class="chart-box" data-chart></div>${stats([
      { label: 'Your earnings', value: money(totals.publisher_micros) },
      { label: 'Ads seen', value: formatCompact(totals.impressions) },
      { label: 'Earned per 1,000 ads', value: money(totals.impressions ? (totals.publisher_micros * 1000) / totals.impressions : 0) },
      { label: 'Watched to the end', value: formatPercent(totals.completes, totals.impressions) },
      { label: 'Clicks', value: formatCompact(totals.clicks), detail: formatPercent(totals.clicks, totals.impressions, 1) },
    ])}`)}
    ${byMedia.items.length > 0 && html`<div class="columns">
      ${section('By video', ranking(byMedia.items, { value: (entry) => entry.publisher_micros, format: money, label: (entry) => html`<a href="${mediaPage(entry.id)}">${entry.label}</a>`, detail: (entry) => formatCount(entry.impressions, 'ad seen', 'ads seen') }))}
      ${section('By country', ranking(byCountry.items, { value: (entry) => entry.publisher_micros, format: money, label: (entry) => countryName(entry.id), detail: (entry) => formatCount(entry.impressions, 'ad seen', 'ads seen') }))}
    </div>`}
    ${section('Payouts', payouts.items.length ? html`${table(payouts.items, [
      { label: 'Requested', value: (payout) => html`${formatDate(payout.requested_at)}${(payout.note || payout.reference) && html`<small>${[payout.reference, payout.note].filter(Boolean).join(', ')}</small>`}` },
      { label: 'Method', value: (payout) => labelize(payout.method) },
      { label: 'Status', value: (payout) => badge(payout.status) },
      { label: 'Amount', numeric: true, value: (payout) => formatMoney(payout.amount_micros, payout.currency) },
    ])}${pagination(payouts, parameters)}` : emptyState('payout', 'No payouts yet', 'Your requests and transfers are listed here.'))}
    ${adjustments.length > 0 && section('Adjustments', table(adjustments, [
      { label: 'Reason', value: (entry) => entry.reason },
      { label: 'Date', value: (entry) => formatDate(entry.created_at) },
      { label: 'Amount', numeric: true, value: (entry) => money(entry.amount_micros) },
    ]))}
  </div>`);
  bindPageSize(parameters);
  areaChart(query('[data-chart]'), report.points.map((point) => ({ day: point.day, value: point.publisher_micros })), { label: 'Earnings per day', format: money });

  // Bound once; the handlers use the data of the latest rendering.
  current = { profile, period, money };
  if (bound) return;
  bound = true;
  onAction(query('#app'), {
    period: () => formDialog('Period', periodFields(current.period), {
      action: 'Show',
      submit: (data) => window.location.assign(withQuery(routes.monetization, { from: data.get('from'), to: data.get('to') })),
    }),
    method: () => formDialog('Payout method', html`
      ${field('Method', select('method', current.profile.program.payout_methods, current.profile.payout_destination?.method))}
      ${field('Details', html`<textarea name="details" required maxlength="1000">${current.profile.payout_destination?.details}</textarea>`, 'For example the account holder and number, or a wallet address with its network.')}`, {
      action: 'Save',
      submit: async (data) => {
        await request(api.monetization_payout_method, { method: 'PUT', json: { method: data.get('method'), details: data.get('details') } });
        toast('Payout method saved.', 'ok');
        await showMonetization();
      },
    }),
    payout: () => {
      const { available_micros: available } = current.profile.balance;
      const { minimum_payout_micros: minimum, currency } = current.profile.program;
      const cents = Math.floor(available / 10_000) / 100;
      formDialog('Request payout', html`
        ${field(`Amount in ${currency}`, html`<input name="amount" type="number" inputmode="decimal" step="0.01" min="${minimum / MICROS}" max="${cents}" value="${cents}" required>`, `Up to ${current.money(available)}`)}
        <p class="muted">Sent by ${labelize(current.profile.payout_destination.method)} to ${current.profile.payout_destination.details}</p>`, {
        action: 'Request payout',
        submit: async (data) => {
          await request(api.monetization_payouts, { method: 'POST', json: { amount_micros: parseMoney(data.get('amount')) } });
          toast('Payout requested.', 'ok');
          await showMonetization();
        },
      });
    },
  });
}


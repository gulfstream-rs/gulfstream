import { request } from '../core/api.js';
import { config, withQuery } from '../core/config.js';
import { onAction, query, renderPage } from '../core/dom.js';
import { countryName, formatBytes, formatCompact, formatCount, formatMoney, formatNumber, formatPercent, formatWatchTime } from '../core/format.js';
import { html } from '../core/html.js';
import { areaChart } from '../components/chart.js';
import { formDialog } from '../components/dialog.js';
import { notice } from '../components/feedback.js';
import { periodFields, periodPicker, readPeriod } from '../components/report.js';
import { pageHeader, ranking, section, stats } from '../components/ui.js';

const ROWS = 8;
const DIMENSIONS = { campaign: 'Revenue by campaign', account: 'Revenue by publisher', media: 'Revenue by video', country: 'Revenue by country' };
const { api, routes } = config;

export default async function showAdminOverview() {
  const period = readPeriod();
  const range = { from: period.from, to: period.to };
  const [overview, ads, ...breakdowns] = await Promise.all([
    request(withQuery(api.admin_overview, range)),
    ...(config.monetization ? [
      request(withQuery(api.admin_ads_report, range)),
      ...Object.keys(DIMENSIONS).map((dimension) => request(withQuery(api.admin_ads_breakdown, { ...range, dimension, limit: ROWS }))),
    ] : []),
  ]);
  const { totals } = overview;
  const money = (micros) => formatMoney(micros, ads.currency);

  renderPage(html`<div class="page">
    ${pageHeader('Administration', { subtitle: 'The whole server at a glance.' })}
    ${config.monetization && overview.applications_pending > 0 && notice(html`<a href="${withQuery(routes.admin_accounts, { monetization_status: 'pending' })}">Review ${formatNumber(overview.applications_pending)} earnings ${overview.applications_pending === 1 ? 'application' : 'applications'}</a>`)}
    ${config.monetization && overview.payouts_requested > 0 && notice(html`<a href="${withQuery(routes.admin_payouts, { status: 'requested' })}">Pay ${formatNumber(overview.payouts_requested)} requested ${overview.payouts_requested === 1 ? 'payout' : 'payouts'}</a>, ${money(overview.payouts_requested_micros)} in total`, 'warn')}
    <section class="panel">${stats([
      { label: 'Accounts', value: formatNumber(overview.accounts_total), detail: overview.accounts_suspended > 0 && `${formatNumber(overview.accounts_suspended)} suspended` },
      { label: 'Videos', value: formatNumber(overview.media_total), detail: overview.media_failed > 0 && `${formatNumber(overview.media_failed)} failed` },
      { label: 'Storage', value: formatBytes(overview.storage_bytes) },
      { label: 'Tasks in progress', value: formatNumber(overview.jobs_active) },
      config.monetization && { label: 'Active campaigns', value: formatNumber(overview.campaigns_active) },
    ])}</section>
    ${periodPicker(period)}
    ${ads && section('Ad revenue', html`<div class="chart-box" data-revenue></div>${stats([
      { label: 'Charged to advertisers', value: money(ads.totals.gross_micros) },
      { label: 'Your part', value: money(ads.totals.gross_micros - ads.totals.publisher_micros) },
      { label: 'Credited to publishers', value: money(ads.totals.publisher_micros) },
      { label: 'Ads seen', value: formatCompact(ads.totals.impressions), detail: `${formatPercent(ads.totals.impressions, ads.totals.starts)} of started ads` },
      { label: 'Clicks', value: formatCompact(ads.totals.clicks), detail: formatPercent(ads.totals.clicks, ads.totals.impressions, 1) },
      { label: 'Failed ads', value: formatCompact(ads.totals.errors) },
    ])}`)}
    ${ads?.totals.impressions > 0 && html`<div class="columns">${breakdowns.map((report, index) => {
      const dimension = Object.keys(DIMENSIONS)[index];
      return section(DIMENSIONS[dimension], ranking(report.items, { value: (entry) => entry.gross_micros, format: money, label: (entry) => (dimension === 'country' ? countryName(entry.id) : entry.label), detail: (entry) => formatCount(entry.impressions, 'ad seen', 'ads seen') }));
    })}</div>`}
    ${section('Views', html`<div class="chart-box" data-views></div>${stats([
      { label: 'Views', value: formatCompact(totals.views) },
      { label: 'Qualified views', value: formatCompact(totals.qualified_views) },
      { label: 'Watch time', value: formatWatchTime(totals.watch_time_ms) },
      { label: 'Traffic', value: formatBytes(totals.bytes_served) },
    ])}`)}
  </div>`);
  areaChart(query('[data-views]'), overview.points.map((point) => ({ day: point.day, value: point.views })), { label: 'Views per day', format: formatCompact });
  if (ads) areaChart(query('[data-revenue]'), ads.points.map((point) => ({ day: point.day, value: point.gross_micros })), { label: 'Ad revenue per day', format: money });
  onAction(query('#app'), {
    period: () => formDialog('Period', periodFields(period), {
      action: 'Show',
      submit: (data) => window.location.assign(withQuery(routes.admin, { from: data.get('from'), to: data.get('to') })),
    }),
  });
}

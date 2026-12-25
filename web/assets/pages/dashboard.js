import { cachedSession, request } from '../core/api.js';
import { config, withQuery } from '../core/config.js';
import { query, renderPage } from '../core/dom.js';
import { formatBytes, formatCompact, formatMoney, formatNumber, formatPercent, formatWatchTime } from '../core/format.js';
import { html } from '../core/html.js';
import { areaChart } from '../components/chart.js';
import { icon } from '../components/icon.js';
import { mediaCard } from '../components/media.js';
import { autoRefresh } from '../components/refresh.js';
import { emptyState, pageHeader, section, stats } from '../components/ui.js';

const RECENT = 6;
const { api, routes } = config;

const count = (items, ...statuses) => items.filter((item) => statuses.includes(item.status)).reduce((sum, item) => sum + item.count, 0);

function earningsPanel(profile) {
  if (!profile) return null;
  const actions = html`<a href="${routes.monetization}">Open earnings</a>`;
  if (profile.status === 'approved') {
    return section('Earnings', html`<dl class="balance"><dt>Available now</dt><dd>${formatMoney(profile.balance.available_micros, profile.program.currency)}</dd></dl><p class="muted">${formatMoney(profile.balance.pending_micros, profile.program.currency)} more is on hold for ${profile.program.hold_days} days after it is earned.</p>`, { actions });
  }
  if (profile.status === 'pending') return section('Earnings', html`<p class="muted">Your application is being reviewed.</p>`, { actions });
  return section('Earn with your videos', html`<p class="muted">Show ads in your videos and keep ${profile.revenue_share_bps / 100}% of the revenue.</p><a class="button button-primary" href="${routes.monetization}">See how it works</a>`);
}

function storagePanel(account) {
  const { storage_used_bytes: used, storage_quota_bytes: quota } = account;
  return section('Storage', html`<p><strong>${formatBytes(used)}</strong> <span class="muted">of ${formatBytes(quota)} used (${formatPercent(used, quota, 1)})</span></p><progress value="${used}" max="${quota}" aria-label="Storage used"></progress>`);
}

async function load() {
  const dashboard = await request(api.dashboard);
  const { analytics_from: from, analytics_to: to } = dashboard;
  const [recent, series, profile] = await Promise.all([
    request(withQuery(api.media, { page_size: RECENT })),
    request(withQuery(api.analytics_time_series, { from, to })),
    config.monetization ? request(api.monetization) : null,
  ]);
  return { dashboard, recent, series, profile };
}

function show({ dashboard, recent, series, profile }) {
  const { account, analytics } = dashboard;
  const active = count(dashboard.media_by_status, 'importing', 'queued', 'processing');
  const failed = count(dashboard.media_by_status, 'failed');
  const uploadButton = html`<a class="button button-primary" href="${routes.upload}">${icon('upload')}Upload video</a>`;

  if (dashboard.media_total === 0) {
    renderPage(html`<div class="page">${pageHeader(`Welcome, ${account.display_name}`)}<section class="panel">${emptyState('upload', 'Upload your first video', 'It is prepared for every screen size automatically. Then share a link or place the player on your site.', uploadButton)}</section>${earningsPanel(profile)}</div>`);
    return;
  }

  renderPage(html`<div class="page">
    ${pageHeader(`Hello, ${account.display_name}`, { actions: html`<a class="button button-primary wide-only" href="${routes.upload}">${icon('upload')}Upload video</a>` })}
    ${section(`Views in the last ${series.points.length} days`, html`
      <div class="chart-box" data-chart></div>
      ${stats([
        { label: 'Views', value: formatCompact(analytics.views) },
        { label: 'Unique viewers', value: formatCompact(analytics.unique_viewers) },
        { label: 'Watch time', value: formatWatchTime(analytics.watch_time_ms) },
        { label: 'Watched to the end', value: formatPercent(analytics.completed_views, analytics.play_starts) },
      ])}`, { actions: html`<a href="${routes.analytics}">Open analytics</a>` })}
    <div class="columns">${earningsPanel(profile)}${storagePanel(account)}</div>
    ${section('Recent videos', html`<div class="media-grid">${recent.items.map(mediaCard)}</div>`, { actions: html`<span class="media-meta">
      ${active > 0 && html`<a href="${routes.jobs}">${formatNumber(active)} processing</a>`}
      ${failed > 0 && html`<a href="${withQuery(routes.media, { status: 'failed' })}">${formatNumber(failed)} failed</a>`}
      <a href="${routes.media}">See all ${formatNumber(dashboard.media_total)}</a></span>` })}
  </div>`);
  areaChart(query('[data-chart]'), series.points.map((point) => ({ day: point.day, value: point.views })), { label: 'Views per day', format: formatCompact });
}

export default async function showDashboard() {
  let snapshot = '';
  const refresh = async () => {
    const data = await load();
    const next = JSON.stringify(data);
    // Redrawing only on changes keeps scrolling and focus undisturbed.
    if (next === snapshot) return;
    snapshot = next;
    show(data);
  };
  await refresh();
  if (cachedSession()) autoRefresh(refresh, config.presentation.dashboard_refresh_seconds);
}

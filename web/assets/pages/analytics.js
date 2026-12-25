import { request } from '../core/api.js';
import { config, endpoint, mediaPage, withQuery } from '../core/config.js';
import { labelize, onAction, query, queryAll, renderPage } from '../core/dom.js';
import { countryName, formatBytes, formatCompact, formatDate, formatPercent, formatWatchTime } from '../core/format.js';
import { html } from '../core/html.js';
import { areaChart } from '../components/chart.js';
import { formDialog } from '../components/dialog.js';
import { periodFields, periodPicker, readPeriod } from '../components/report.js';
import { emptyState, pageHeader, ranking, readParameters, section, stats } from '../components/ui.js';

const ROWS = 10;
const { api, features, options, routes } = config;

const METRICS = {
  views: ['Views', formatCompact],
  unique_viewers: ['Unique viewers', formatCompact],
  watch_time_ms: ['Watch time', formatWatchTime],
  qualified_views: ['Qualified views', formatCompact],
  completed_views: ['Completed', formatCompact],
  bytes_served: ['Traffic', formatBytes],
};

const DIMENSIONS = {
  country: ['Countries', (entry) => countryName(entry.value)],
  device: ['Devices', (entry) => ({ tv: 'TV' })[entry.value] ?? labelize(entry.value)],
  referrer: ['Where viewers come from', (entry) => ({ direct: 'Direct or unknown', internal: 'This site' })[entry.value] ?? entry.value],
  surface: ['Player', (entry) => ({ watch: 'Watch page', embed: 'Embedded player' })[entry.value] ?? labelize(entry.value)],
};

function breakdownPanel(report) {
  const [title, label] = DIMENSIONS[report.dimension] ?? [labelize(report.dimension), (entry) => entry.value];
  if (report.dimension === 'country' && !report.geolocation_enabled) return section(title, html`<p class="muted">This server does not determine countries. An administrator can set up a geolocation database or a trusted country header.</p>`);
  const total = report.items.reduce((sum, entry) => sum + entry.views, 0);
  return section(title, report.items.length
    ? ranking(report.items, { value: (entry) => entry.views, format: formatCompact, label, detail: (entry) => `${formatPercent(entry.views, total)}, ${formatWatchTime(entry.watch_time_ms)} watched` })
    : html`<p class="muted">No data in this period.</p>`);
}

export default async function showAnalytics() {
  const { media_id: mediaId } = readParameters('media_id');
  const period = readPeriod();
  const range = { from: period.from, to: period.to, media_id: mediaId };
  const [summary, series, media, top, ...breakdowns] = await Promise.all([
    request(withQuery(api.analytics_summary, range)),
    request(withQuery(api.analytics_time_series, range)),
    mediaId ? request(endpoint(api.media_item_template, mediaId)) : null,
    mediaId ? null : request(withQuery(api.analytics_top_media, { from: period.from, to: period.to, limit: ROWS })),
    ...options.breakdown_dimensions.map((dimension) => request(withQuery(api.analytics_breakdown, { ...range, dimension, limit: ROWS }))),
  ]);
  const { totals } = summary;
  let metric = 'views';

  renderPage(html`<div class="page">
    ${pageHeader(media ? media.title : 'Analytics', { subtitle: `${formatDate(`${period.from}T12:00:00Z`)} – ${formatDate(`${period.to}T12:00:00Z`)}`, back: media && { href: mediaPage(media.id), label: 'Video' } })}
    ${!features.analytics && html`<section class="panel">${emptyState('analytics', 'Tracking is turned off', 'This server does not record new views.')}</section>`}
    ${periodPicker(period, { media_id: mediaId })}
    <section class="panel">
      <div class="chips" role="group" aria-label="Metric">${Object.entries(METRICS).map(([name, [label]]) => html`<button type="button" data-action="metric" data-metric="${name}" aria-pressed="${name === metric}">${label}</button>`)}</div>
      <div class="chart-box" data-chart></div>
      ${stats([
        { label: 'Views', value: formatCompact(totals.views), detail: `${formatCompact(totals.play_starts)} started` },
        { label: 'Unique viewers', value: formatCompact(totals.unique_viewers) },
        { label: 'Watch time', value: formatWatchTime(totals.watch_time_ms) },
        { label: 'Qualified views', value: formatCompact(totals.qualified_views), detail: `At least ${features.qualified_view_seconds} s watched` },
        { label: 'Watched to the end', value: formatPercent(totals.completed_views, totals.play_starts) },
        { label: 'Traffic', value: formatBytes(totals.bytes_served) },
      ])}
    </section>
    ${top?.items.length > 0 && section('Top videos', ranking(top.items, { value: (entry) => entry.views, format: formatCompact, label: (entry) => html`<a href="${withQuery(routes.analytics, { media_id: entry.media_id, days: period.days, from: period.days ? null : period.from, to: period.days ? null : period.to })}">${entry.title}</a>`, detail: (entry) => `${formatWatchTime(entry.watch_time_ms)} watched` }))}
    <div class="columns">${breakdowns.map(breakdownPanel)}</div>
  </div>`, media?.title);

  const draw = () => {
    const [label, format] = METRICS[metric];
    // A fresh element drops the observer of the previous chart.
    const previous = query('[data-chart]');
    const container = previous.cloneNode(false);
    previous.replaceWith(container);
    areaChart(container, series.points.map((point) => ({ day: point.day, value: point[metric] })), { label: `${label} per day`, format });
  };
  draw();
  onAction(query('#app'), {
    metric: (button) => {
      metric = button.dataset.metric;
      queryAll('[data-metric]').forEach((item) => item.setAttribute('aria-pressed', item === button));
      draw();
    },
    period: () => formDialog('Period', periodFields(period), {
      action: 'Show',
      submit: (data) => window.location.assign(withQuery(routes.analytics, { media_id: mediaId, from: data.get('from'), to: data.get('to') })),
    }),
  });
}

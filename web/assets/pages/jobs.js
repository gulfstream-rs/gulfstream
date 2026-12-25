import { request } from '../core/api.js';
import { config, mediaPage, withQuery } from '../core/config.js';
import { labelize, renderPage } from '../core/dom.js';
import { formatRelative } from '../core/format.js';
import { html } from '../core/html.js';
import { autoRefresh } from '../components/refresh.js';
import { badge, bindPageSize, chips, emptyState, pageHeader, pagination, readParameters, table } from '../components/ui.js';

const { api, options } = config;

export default async function showJobs() {
  const parameters = readParameters('status', 'kind', 'page', 'page_size');
  const refresh = async () => {
    const result = await request(withQuery(api.jobs, parameters));
    renderPage(html`<div class="page">
      ${pageHeader('Processing', { subtitle: 'Imports, conversions and deletions of your videos.' })}
      ${chips('status', options.job_statuses, parameters.status, { parameters })}
      ${chips('kind', options.job_kinds, parameters.kind, { parameters, all: 'All tasks' })}
      <section class="panel">${result.items.length ? html`${table(result.items, [
        { label: 'Video', value: (job) => html`<a href="${mediaPage(job.media_id)}">${job.media_title}</a>${job.error_message && html`<small>${job.error_message}</small>`}` },
        { label: 'Task', value: (job) => labelize(job.kind) },
        { label: 'Status', value: (job) => badge(job.status) },
        { label: 'Attempts', value: (job) => `${job.attempts} of ${job.maximum_attempts}` },
        { label: 'Updated', value: (job) => formatRelative(job.updated_at) },
      ])}${pagination(result, parameters)}` : emptyState('queue', 'No tasks here', 'New uploads show up while they are being prepared.')}</section>
    </div>`);
    bindPageSize(parameters);
  };
  await refresh();
  autoRefresh(refresh, config.presentation.jobs_refresh_seconds);
}

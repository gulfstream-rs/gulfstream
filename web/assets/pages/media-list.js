import { request } from '../core/api.js';
import { config, withQuery } from '../core/config.js';
import { queryAll, renderPage } from '../core/dom.js';
import { formatNumber } from '../core/format.js';
import { html } from '../core/html.js';
import { icon } from '../components/icon.js';
import { isInProgress, mediaCard } from '../components/media.js';
import { autoRefresh } from '../components/refresh.js';
import { bindPageSize, chips, emptyState, pageHeader, pagination, readParameters } from '../components/ui.js';

const { api, routes, options } = config;

export default async function showLibrary() {
  const parameters = readParameters('search', 'status', 'visibility', 'page', 'page_size');
  const { search, status, visibility } = parameters;
  const filtered = Boolean(search || status || visibility);

  const refresh = async () => {
    const result = await request(withQuery(api.media, parameters));
    const typing = document.activeElement?.name === 'search';
    if (typing) return result;
    renderPage(html`<div class="page">
      ${pageHeader('Library', { subtitle: result.total > 0 && `${formatNumber(result.total)} ${result.total === 1 ? 'video' : 'videos'}`, actions: html`<a class="button button-primary wide-only" href="${routes.upload}">${icon('upload')}Upload</a>` })}
      <div class="toolbar">
        <form class="search" role="search">${icon('search')}<input type="search" name="search" value="${search}" placeholder="Search by title" aria-label="Search by title" enterkeyhint="search">${status && html`<input type="hidden" name="status" value="${status}">`}${visibility && html`<input type="hidden" name="visibility" value="${visibility}">`}</form>
        ${chips('visibility', options.media_visibilities, visibility, { parameters })}
      </div>
      ${(status || result.items.some((media) => media.status !== 'ready')) && chips('status', options.media_statuses, status, { parameters, all: 'Any status' })}
      ${result.items.length > 0
        ? html`<div class="media-grid">${result.items.map(mediaCard)}</div>${pagination(result, parameters)}`
        : filtered
          ? emptyState('search', 'No matching videos', 'Try other words or remove the filters.', html`<a class="button" href="${routes.media}">Show all videos</a>`)
          : emptyState('library', 'Your library is empty', 'Videos you upload or import appear here.', html`<a class="button button-primary" href="${routes.upload}">Upload video</a>`)}
    </div>`);
    bindPageSize(parameters);
    // Leaves empty fields out of the address.
    document.querySelector('.search').addEventListener('submit', (event) => {
      queryAll('input', event.target).forEach((input) => { input.disabled = !input.value.trim(); });
    });
    return result;
  };
  const result = await refresh();
  if (result.items.some(isInProgress)) autoRefresh(refresh, config.presentation.jobs_refresh_seconds);
}

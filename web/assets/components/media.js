import { mediaPage, posterUrl } from '../core/config.js';
import { labelize } from '../core/dom.js';
import { formatDuration, formatRelative } from '../core/format.js';
import { html } from '../core/html.js';
import { icon } from './icon.js';
import { badge } from './ui.js';

const IN_PROGRESS = ['importing', 'queued', 'processing', 'deleting'];
export const isInProgress = (media) => IN_PROGRESS.includes(media.status);

export function mediaCard(media) {
  return html`<a class="media-card" href="${mediaPage(media.id)}">
    <span class="poster">${icon('film')}
      ${media.poster_url && html`<img src="${posterUrl(media.id)}" alt="" loading="lazy">`}
      ${media.status !== 'ready' && badge(media.status)}
      ${media.duration_ms !== null && html`<time>${formatDuration(media.duration_ms)}</time>`}
    </span>
    <h3>${media.title}</h3>
    <span class="media-meta"><span>${labelize(media.visibility)}</span><span>${formatRelative(media.created_at)}</span></span>
  </a>`;
}

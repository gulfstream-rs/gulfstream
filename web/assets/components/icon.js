import { html } from '../core/html.js';

/** Icon of the sprite in `web/shell.html`. */
export function icon(name) {
  return html`<svg class="icon" aria-hidden="true"><use href="#i-${name}"/></svg>`;
}

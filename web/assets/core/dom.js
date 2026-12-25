import { config } from './config.js';

export const query = (selector, scope = document) => scope.querySelector(selector);
export const queryAll = (selector, scope = document) => [...scope.querySelectorAll(selector)];

/** Replaces the content of an element with an `html` template result. */
export function render(element, content) {
  element.innerHTML = String(content);
}

/** Renders the page body. */
export function renderPage(content, title) {
  const app = query('#app');
  render(app, content);
  app.removeAttribute('aria-busy');
  if (title) document.title = `${title} · ${config.site.name}`;
}

/** Runs the handler named by `data-action` of the clicked element. */
export function onAction(scope, handlers) {
  scope.addEventListener('click', (event) => {
    const element = event.target.closest('[data-action]');
    if (element && scope.contains(element)) handlers[element.dataset.action]?.(element, event);
  });
}

export async function copyText(value) {
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    // Clipboard access needs HTTPS or localhost.
    return false;
  }
}

export function labelize(value) {
  const text = String(value ?? '').replaceAll('_', ' ');
  return text.charAt(0).toUpperCase() + text.slice(1);
}

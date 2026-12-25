import { query, render } from '../core/dom.js';
import { html } from '../core/html.js';
import { withBusy } from './feedback.js';
import { icon } from './icon.js';

/** Opens a modal: a bottom sheet on phones, a centered panel elsewhere. */
export function sheet(title, body, { wide = false } = {}) {
  const dialog = document.createElement('dialog');
  dialog.className = wide ? 'dialog dialog-wide' : 'dialog';
  dialog.setAttribute('aria-label', title);
  render(dialog, html`<header class="dialog-header"><h2>${title}</h2><button class="icon-button" type="button" data-close aria-label="Close">${icon('close')}</button></header><div class="dialog-body">${body}</div>`);
  dialog.addEventListener('click', (event) => {
    if (event.target === dialog || event.target.closest('[data-close]')) dialog.close();
  });
  dialog.addEventListener('close', () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  return dialog;
}

/** Form in a dialog. `submit` receives the form data; errors stay visible in the form. */
export function formDialog(title, fields, { action, danger = false, wide = false, submit }) {
  const dialog = sheet(title, html`<form class="form" method="dialog">
    ${fields}
    <p class="form-error" role="alert" hidden></p>
    <div class="form-actions"><button class="button" type="button" data-close>Cancel</button><button class="button ${danger ? 'button-danger' : 'button-primary'}" type="submit">${action}</button></div>
  </form>`, { wide });
  const form = query('form', dialog);
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(form, async (data) => {
      await submit(data, form);
      dialog.close();
    });
  });
  return dialog;
}

/** Runs `action` with the form data, showing progress and errors in the form. */
export async function submitForm(form, action) {
  const error = query('.form-error', form);
  error.hidden = true;
  try {
    await withBusy(query('[type="submit"]', form), () => action(new FormData(form)));
  } catch (cause) {
    error.textContent = cause.message;
    error.hidden = false;
  }
}

/** Resolves to `true` when the person confirms. */
export function confirmAction(title, text, action) {
  return new Promise((resolve) => {
    let confirmed = false;
    const dialog = formDialog(title, html`<p>${text}</p>`, { action, danger: true, submit: () => { confirmed = true; } });
    dialog.addEventListener('close', () => resolve(confirmed));
  });
}

import { login } from '../core/api.js';
import { config } from '../core/config.js';
import { query, renderPage } from '../core/dom.js';
import { html } from '../core/html.js';
import { submitForm } from '../components/dialog.js';
import { field } from '../components/ui.js';

/** Only paths of this site are followed after signing in. */
function destination() {
  const next = new URLSearchParams(window.location.search).get('next');
  if (!next) return config.routes.dashboard;
  const target = new URL(next, window.location.origin);
  return target.origin === window.location.origin ? target.href : config.routes.dashboard;
}

export default async function showLogin() {
  renderPage(html`<div class="auth">
    <header class="auth-header"><svg class="logo" aria-hidden="true"><use href="#logo"/></svg><h1>Sign in to ${config.site.name}</h1></header>
    <form class="panel form" data-login>
      ${field('Email', html`<input name="email" type="email" autocomplete="username" required autofocus>`)}
      ${field('Password', html`<input name="password" type="password" autocomplete="current-password" required>`)}
      <p class="form-error" role="alert" hidden></p>
      <button class="button button-primary" type="submit">Sign in</button>
    </form>
    ${config.registration.mode !== 'disabled' && html`<p class="auth-footer">New here? <a href="${config.routes.register}">Create an account</a></p>`}
  </div>`);
  const form = query('[data-login]');
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(form, async (data) => {
      await login(data.get('email'), data.get('password'));
      window.location.replace(destination());
    });
  });
}

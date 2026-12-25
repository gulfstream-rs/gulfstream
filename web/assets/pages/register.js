import { login, request } from '../core/api.js';
import { config } from '../core/config.js';
import { query, renderPage } from '../core/dom.js';
import { html } from '../core/html.js';
import { submitForm } from '../components/dialog.js';
import { emptyState, field } from '../components/ui.js';

const { limits, registration, routes } = config;

export default async function showRegister() {
  if (registration.mode === 'disabled') {
    renderPage(html`<div class="auth">${emptyState('account', 'Registration is closed', 'Ask the administrator of this server for an account.', html`<a class="button" href="${routes.login}">Sign in</a>`)}</div>`);
    return;
  }
  renderPage(html`<div class="auth">
    <header class="auth-header"><svg class="logo" aria-hidden="true"><use href="#logo"/></svg><h1>Create your account</h1><p>${config.site.tagline}</p></header>
    <form class="panel form" data-register>
      ${field('Name', html`<input name="display_name" autocomplete="name" maxlength="${limits.maximum_display_name_bytes}" required autofocus>`)}
      ${field('Email', html`<input name="email" type="email" autocomplete="username" required>`)}
      ${field('Password', html`<input name="password" type="password" autocomplete="new-password" minlength="${limits.minimum_password_bytes}" maxlength="${limits.maximum_password_bytes}" required>`, `At least ${limits.minimum_password_bytes} characters.`)}
      ${registration.mode === 'admin_token' && field('Registration token', html`<input name="token" type="password" autocomplete="off" required>`, 'You get it from the administrator of this server.')}
      <p class="form-error" role="alert" hidden></p>
      <button class="button button-primary" type="submit">Create account</button>
    </form>
    <p class="auth-footer">Already registered? <a href="${routes.login}">Sign in</a></p>
  </div>`);
  const form = query('[data-register]');
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(form, async (data) => {
      const [email, password] = [data.get('email'), data.get('password')];
      const headers = registration.mode === 'admin_token' ? { [registration.admin_header_name]: data.get('token') } : {};
      await request(config.api.accounts, { method: 'POST', json: { email, password, display_name: data.get('display_name') }, headers, allowSignedOut: true });
      await login(email, password);
      window.location.replace(routes.dashboard);
    });
  });
}

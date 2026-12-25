import { logout, request } from '../core/api.js';
import { config, endpoint } from '../core/config.js';
import { copyText, onAction, query, render, renderPage } from '../core/dom.js';
import { formatBytes, formatDate, formatPercent, formatRelative } from '../core/format.js';
import { html } from '../core/html.js';
import { confirmAction, formDialog, sheet, submitForm } from '../components/dialog.js';
import { attempt, notice, toast } from '../components/feedback.js';
import { icon } from '../components/icon.js';
import { copyField, field, pageHeader, section, stats, table } from '../components/ui.js';

const THEME_KEY = 'gulfstream:theme';
const THEMES = [['system', 'Same as device'], ['light', 'Light'], ['dark', 'Dark']];
const { api, limits } = config;

const currentTheme = () => document.documentElement.dataset.theme ?? 'system';

function setTheme(theme) {
  const root = document.documentElement;
  if (theme === 'system') delete root.dataset.theme;
  else root.dataset.theme = theme;
  try {
    if (theme === 'system') localStorage.removeItem(THEME_KEY);
    else localStorage.setItem(THEME_KEY, theme);
  } catch { /* Applies to this page only. */ }
}

const themeButtons = () => THEMES.map(([value, label]) => html`<button type="button" data-action="theme" data-value="${value}" aria-pressed="${value === currentTheme()}">${label}</button>`);

async function showKeys() {
  const keys = (await request(api.api_keys)).filter((key) => !key.revoked_at);
  render(query('[data-keys]'), keys.length ? table(keys, [
    { label: 'Name', value: (key) => key.name },
    { label: 'Created', value: (key) => formatDate(key.created_at) },
    { label: 'Last used', value: (key) => (key.last_used_at ? formatRelative(key.last_used_at) : 'Never') },
    { label: '', value: (key) => html`<button class="button button-quiet-danger" type="button" data-action="revoke" data-id="${key.id}" data-name="${key.name}">Revoke</button>` },
  ]) : html`<p class="muted">You have no keys.</p>`);
}

export default async function showAccount() {
  const account = await request(api.account);
  const { storage_used_bytes: used, storage_quota_bytes: quota } = account;
  renderPage(html`<div class="page">
    ${pageHeader('Account', { subtitle: account.email, actions: html`<button class="button" type="button" data-action="logout">${icon('logout')}Sign out</button>` })}
    <div class="columns">
      ${section('Profile', html`<form class="form" data-profile>
        ${field('Name', html`<input name="display_name" value="${account.display_name}" maxlength="${limits.maximum_display_name_bytes}" autocomplete="name" required>`)}
        <p class="form-error" role="alert" hidden></p>
        <div class="form-actions"><button class="button button-primary" type="submit">Save name</button></div>
      </form>`)}
      ${section('Storage', html`${stats([{ label: 'Used', value: formatBytes(used), detail: `${formatPercent(used, quota, 1)} of ${formatBytes(quota)}` }, { label: 'Free', value: formatBytes(quota - used) }])}<progress value="${used}" max="${quota}" aria-label="Storage used"></progress>`)}
      ${section('Password', html`<form class="form" data-password>
        <input type="text" name="username" autocomplete="username" value="${account.email}" hidden>
        ${field('Current password', html`<input name="current_password" type="password" autocomplete="current-password" required>`)}
        ${field('New password', html`<input name="new_password" type="password" autocomplete="new-password" minlength="${limits.minimum_password_bytes}" maxlength="${limits.maximum_password_bytes}" required>`, `At least ${limits.minimum_password_bytes} characters. All other devices are signed out.`)}
        <p class="form-error" role="alert" hidden></p>
        <div class="form-actions"><button class="button button-primary" type="submit">Change password</button></div>
      </form>`)}
      ${section('Appearance', html`<div class="chips" role="group" aria-label="Theme" data-themes>${themeButtons()}</div>`)}
    </div>
    ${section('API keys', html`<p class="muted">Keys let your programs use the <a href="${config.links.documentation}" target="_blank" rel="noopener">API</a> on your behalf. Never put them into web pages or apps.</p><div data-keys></div>`, { actions: html`<button class="button" type="button" data-action="create">${icon('key')}Create key</button>` })}
  </div>`);
  await showKeys();

  query('[data-profile]').addEventListener('submit', (event) => {
    event.preventDefault();
    submitForm(event.target, async (data) => {
      await request(api.account, { method: 'PATCH', json: { display_name: data.get('display_name') } });
      toast('Name saved.', 'ok');
    });
  });
  query('[data-password]').addEventListener('submit', (event) => {
    event.preventDefault();
    const form = event.target;
    submitForm(form, async (data) => {
      await request(api.password, { method: 'PUT', json: { current_password: data.get('current_password'), new_password: data.get('new_password') } });
      form.reset();
      toast('Password changed.', 'ok');
    });
  });

  const copy = async (button) => toast(await copyText(button.dataset.value) ? 'Copied.' : 'Copying is blocked. Select the text and copy it.');
  onAction(query('#app'), {
    logout: (button) => attempt(button, logout),
    theme: (button) => {
      setTheme(button.dataset.value);
      render(query('[data-themes]'), html`${themeButtons()}`);
    },
    create: () => formDialog('Create API key', field('Name', html`<input name="name" maxlength="${limits.maximum_api_key_name_bytes}" placeholder="Website backend" required autofocus autocomplete="off">`, 'Helps you recognize the key later.'), {
      action: 'Create key',
      submit: async (data) => {
        const issued = await request(api.api_keys, { method: 'POST', json: { name: data.get('name') } });
        await showKeys();
        const dialog = sheet('Your new key', html`<div class="form">${notice('Copy the key now. It is shown only once.', 'warn')}${copyField(issued.name, issued.api_key)}<div class="form-actions"><button class="button button-primary" type="button" data-close>Done</button></div></div>`);
        onAction(dialog, { copy });
      },
    }),
    revoke: async (button) => {
      if (!await confirmAction('Revoke key?', `Programs using “${button.dataset.name}” lose access immediately.`, 'Revoke key')) return;
      if (await attempt(button, () => request(endpoint(api.api_key_template, button.dataset.id), { method: 'DELETE' }))) await showKeys();
    },
  });
}

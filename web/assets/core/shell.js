import { icon } from '../components/icon.js';
import { sheet } from '../components/dialog.js';
import { cachedSession, logout, session } from './api.js';
import { config, page } from './config.js';
import { query, render } from './dom.js';
import { html } from './html.js';

const { routes } = config;
const earning = Boolean(config.monetization);
const item = (id, label, iconName, href, pages = [id]) => ({ label, iconName, href, active: pages.includes(page) });

const HOME = item('dashboard', 'Home', 'home', routes.dashboard);
const LIBRARY = item('media', 'Library', 'library', routes.media, ['media', 'media_detail']);
const UPLOAD = item('upload', 'Upload', 'upload', routes.upload);
const ANALYTICS = item('analytics', 'Analytics', 'analytics', routes.analytics);
const EARNINGS = earning && item('monetization', 'Earnings', 'earnings', routes.monetization);
const PROCESSING = item('jobs', 'Processing', 'queue', routes.jobs);
const ACCOUNT = item('account', 'Account', 'account', routes.account);
const ADMIN = [
  item('admin', 'Overview', 'admin', routes.admin),
  item('admin_accounts', 'Accounts', 'accounts', routes.admin_accounts),
  earning && item('admin_campaigns', 'Campaigns', 'campaign', routes.admin_campaigns),
  earning && item('admin_payouts', 'Payouts', 'payout', routes.admin_payouts),
];

const link = (entry) => entry && html`<a href="${entry.href}"${entry.active && html` aria-current="page"`}>${icon(entry.iconName)}<span>${entry.label}</span></a>`;

function toggleTheme() {
  const root = document.documentElement;
  const dark = root.dataset.theme ? root.dataset.theme === 'dark' : window.matchMedia('(prefers-color-scheme: dark)').matches;
  root.dataset.theme = dark ? 'light' : 'dark';
  try { localStorage.setItem('gulfstream:theme', root.dataset.theme); } catch { /* Applies to this page only. */ }
}

const secondary = () => html`
  <a href="${config.links.documentation}" target="_blank" rel="noopener">${icon('book')}<span>Documentation</span></a>
  <button type="button" data-shell="theme">${icon('theme')}<span>Switch theme</span></button>
  <button type="button" data-shell="logout">${icon('logout')}<span>Sign out</span></button>`;

function renderNavigation(account) {
  const admin = account?.role === 'admin';
  render(query('[data-sidebar]'), html`
    ${[HOME, LIBRARY, UPLOAD, PROCESSING, ANALYTICS, EARNINGS].map(link)}
    ${admin && html`<span class="nav-title">Administration</span>${ADMIN.map(link)}`}`);
  render(query('[data-topbar-end]'), html`${link(ACCOUNT)}${secondary()}`);
  const more = [PROCESSING, EARNINGS, ACCOUNT, ...(admin ? ADMIN : [])];
  render(query('[data-tabbar]'), html`
    ${[HOME, LIBRARY].map(link)}
    <a class="tab-upload" href="${UPLOAD.href}"${UPLOAD.active && html` aria-current="page"`}>${icon('plus')}<span>Upload</span></a>
    ${link(ANALYTICS)}
    <button type="button" data-shell="more"${more.some((entry) => entry?.active) && html` aria-current="page"`}>${icon('more')}<span>More</span></button>`);
  return more;
}

/** Renders the navigation and keeps it in sync with the session. */
export function startShell() {
  query('[data-home]').href = routes.dashboard;
  if (page === 'login' || page === 'register') return;
  let more = renderNavigation(cachedSession()?.account);
  session().then((value) => { more = renderNavigation(value?.account); }).catch(() => {});

  document.addEventListener('click', async (event) => {
    const control = event.target.closest('[data-shell]')?.dataset.shell;
    if (control === 'theme') toggleTheme();
    if (control === 'logout') logout().catch(() => window.location.assign(routes.login));
    if (control === 'more') sheet('More', html`<nav class="sheet-nav" aria-label="More">${more.map(link)}<hr>${secondary()}</nav>`);
  });
}

import { cachedSession, goToLogin, session } from './core/api.js';
import { page } from './core/config.js';
import { renderPage } from './core/dom.js';
import { startShell } from './core/shell.js';
import { errorState } from './components/feedback.js';

const PAGES = {
  dashboard: () => import('./pages/dashboard.js'),
  login: () => import('./pages/login.js'),
  register: () => import('./pages/register.js'),
  upload: () => import('./pages/upload.js'),
  media: () => import('./pages/media-list.js'),
  media_detail: () => import('./pages/media-detail.js'),
  jobs: () => import('./pages/jobs.js'),
  analytics: () => import('./pages/analytics.js'),
  monetization: () => import('./pages/monetization.js'),
  account: () => import('./pages/account.js'),
  admin: () => import('./pages/admin-overview.js'),
  admin_accounts: () => import('./pages/admin-accounts.js'),
  admin_campaigns: () => import('./pages/admin-campaigns.js'),
  admin_payouts: () => import('./pages/admin-payouts.js'),
};

startShell();
try {
  const signedOutPage = page === 'login' || page === 'register';
  if (!signedOutPage && !cachedSession() && !(await session())) await goToLogin();
  const { default: show } = await PAGES[page]();
  await show();
} catch (error) {
  renderPage(errorState(error));
  document.querySelector('[data-reload]').addEventListener('click', () => window.location.reload());
}

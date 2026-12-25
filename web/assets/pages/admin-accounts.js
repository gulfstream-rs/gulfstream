import { request } from '../core/api.js';
import { config, endpoint, withQuery } from '../core/config.js';
import { labelize, onAction, query, queryAll, renderPage } from '../core/dom.js';
import { formatBytes, formatDate, formatMoney, formatNumber, parseMoney } from '../core/format.js';
import { html } from '../core/html.js';
import { formDialog, sheet } from '../components/dialog.js';
import { attempt, toast } from '../components/feedback.js';
import { icon } from '../components/icon.js';
import { badge, bindPageSize, chips, emptyState, field, pageHeader, pagination, readParameters, select, stats, table } from '../components/ui.js';

const GIB = 1024 ** 3;
const { api, options, routes } = config;
const earning = Boolean(config.monetization);

export default async function showAccounts() {
  const parameters = readParameters('search', 'status', 'role', 'monetization_status', 'page', 'page_size');

  const refresh = async () => {
    const result = await request(withQuery(api.admin_accounts, parameters));
    renderPage(html`<div class="page">
      ${pageHeader('Accounts', { subtitle: formatNumber(result.total) })}
      <div class="toolbar">
        <form class="search" role="search">${icon('search')}<input type="search" name="search" value="${parameters.search}" placeholder="Search by email or name" aria-label="Search by email or name" enterkeyhint="search">${['status', 'role', 'monetization_status'].map((name) => parameters[name] && html`<input type="hidden" name="${name}" value="${parameters[name]}">`)}</form>
        ${chips('status', options.account_statuses, parameters.status, { parameters })}
      </div>
      ${earning && chips('monetization_status', options.monetization_statuses, parameters.monetization_status, { parameters, all: 'Any earnings status', label: (value) => (value === 'disabled' ? 'Not enrolled' : labelize(value)) })}
      <section class="panel">${result.items.length ? html`${table(result.items, [
        { label: 'Account', value: (account) => html`${account.display_name}<small>${account.email}</small>` },
        { label: 'Role', value: (account) => labelize(account.role) },
        { label: 'Status', value: (account) => badge(account.status) },
        earning && { label: 'Earnings', value: (account) => badge(account.monetization_status) },
        { label: 'Storage', numeric: true, value: (account) => `${formatBytes(account.storage_used_bytes)} of ${formatBytes(account.storage_quota_bytes)}` },
        { label: 'Joined', value: (account) => formatDate(account.created_at) },
        { label: '', value: (account) => html`<button class="button" type="button" data-action="manage" data-id="${account.id}">Manage</button>` },
      ].filter(Boolean))}${pagination(result, parameters)}` : emptyState('accounts', 'No matching accounts', 'Try other words or remove the filters.', html`<a class="button" href="${routes.admin_accounts}">Show all accounts</a>`)}</section>
    </div>`);
    bindPageSize(parameters);
    query('.search').addEventListener('submit', (event) => {
      queryAll('input', event.target).forEach((input) => { input.disabled = !input.value.trim(); });
    });
  };

  const edit = (account) => {
    const quota = +(account.storage_quota_bytes / GIB).toFixed(3);
    return formDialog(account.display_name, html`
      <div class="form-row">${field('Status', select('status', options.account_statuses, account.status))}${field('Role', select('role', options.account_roles, account.role))}</div>
      ${field('Storage limit in GB', html`<input name="quota" type="number" inputmode="decimal" min="0.001" step="any" value="${quota}" required>`)}
      ${earning && html`<div class="form-row">
        ${field('Earnings', select('monetization_status', options.monetization_statuses, account.monetization_status, { label: (value) => (value === 'disabled' ? 'Not enrolled' : labelize(value)) }))}
        ${field('Revenue share in %', html`<input name="share" type="number" inputmode="decimal" min="0" max="100" step="0.01" value="${account.revenue_share_bps === null ? '' : account.revenue_share_bps / 100}" placeholder="${config.monetization.default_revenue_share_bps / 100}">`, 'Empty uses the default.')}
      </div>`}`, {
      action: 'Save',
      submit: async (data) => {
        const values = { status: data.get('status'), role: data.get('role') };
        // The field is rounded, so its bytes only count when it was edited.
        if (Number(data.get('quota')) !== quota) values.storage_quota_bytes = Math.round(Number(data.get('quota')) * GIB);
        if (earning) {
          values.monetization_status = data.get('monetization_status');
          values.revenue_share_bps = data.get('share') === '' ? null : Math.round(Number(data.get('share')) * 100);
        }
        const changes = Object.fromEntries(Object.entries(values).filter(([name, value]) => value !== account[name]));
        if (Object.keys(changes).length === 0) return;
        await request(endpoint(api.admin_account_template, account.id), { method: 'PATCH', json: changes });
        toast('Account saved.', 'ok');
        await refresh();
      },
    });
  };

  const adjust = (account) => formDialog('Adjust balance', html`
    ${field(`Amount in ${config.monetization.currency}`, html`<input name="amount" type="number" inputmode="decimal" step="0.01" required placeholder="-12.50">`, 'A negative amount reduces the balance.')}
    ${field('Reason', html`<input name="reason" maxlength="500" required>`, 'The publisher sees it.')}`, {
    action: 'Adjust balance',
    submit: async (data) => {
      await request(endpoint(api.admin_adjustments_template, account.id), { method: 'POST', json: { amount_micros: parseMoney(data.get('amount')), reason: data.get('reason') } });
      toast('Balance adjusted.', 'ok');
    },
  });

  await refresh();
  onAction(query('#app'), {
    manage: (button) => attempt(button, async () => {
      const account = await request(endpoint(api.admin_account_template, button.dataset.id));
      const { balance } = account;
      const dialog = sheet(account.display_name, html`<div class="form">
        <p class="muted">${account.email}</p>
        ${stats([{ label: 'Videos', value: formatNumber(account.media_total) }, { label: 'Storage', value: formatBytes(account.storage_used_bytes) },
          earning && { label: 'Available', value: formatMoney(balance.available_micros) }, earning && { label: 'On hold', value: formatMoney(balance.pending_micros) }, earning && { label: 'Paid out', value: formatMoney(balance.paid_micros) }])}
        ${account.adjustments.length > 0 && table(account.adjustments, [
          { label: 'Adjustment', value: (entry) => entry.reason },
          { label: 'Date', value: (entry) => formatDate(entry.created_at) },
          { label: 'Amount', numeric: true, value: (entry) => formatMoney(entry.amount_micros) },
        ])}
        <div class="form-actions">${earning && html`<button class="button" type="button" data-action="adjust">Adjust balance</button>`}<button class="button button-primary" type="button" data-action="edit">${icon('edit')}Edit access</button></div>
      </div>`, { wide: true });
      onAction(dialog, {
        edit: () => { dialog.close(); edit(account); },
        adjust: () => { dialog.close(); adjust(account); },
      });
    }),
  });
}

import { request } from '../core/api.js';
import { config, endpoint, withQuery } from '../core/config.js';
import { labelize, onAction, query, renderPage } from '../core/dom.js';
import { formatDate, formatMoney } from '../core/format.js';
import { html } from '../core/html.js';
import { formDialog } from '../components/dialog.js';
import { toast } from '../components/feedback.js';
import { badge, bindPageSize, chips, emptyState, field, pageHeader, pagination, readParameters, table } from '../components/ui.js';

const { api, options } = config;

export default async function showPayouts() {
  const parameters = readParameters('status', 'page', 'page_size');
  let payouts = [];
  const refresh = async () => {
    const result = await request(withQuery(api.admin_payouts, parameters));
    payouts = result.items;
    renderPage(html`<div class="page">
      ${pageHeader('Payouts', { subtitle: 'Transfer the money yourself, then record it here.' })}
      ${chips('status', options.payout_statuses, parameters.status, { parameters })}
      <section class="panel">${payouts.length ? html`${table(payouts, [
        { label: 'Publisher', value: (payout) => html`${payout.account_email}<small>${labelize(payout.method)}: ${payout.details}</small>` },
        { label: 'Requested', value: (payout) => formatDate(payout.requested_at) },
        { label: 'Status', value: (payout) => html`${badge(payout.status)}${payout.reference && html`<small>${payout.reference}</small>`}` },
        { label: 'Amount', numeric: true, value: (payout) => formatMoney(payout.amount_micros, payout.currency) },
        { label: '', value: (payout) => payout.status === 'requested' && html`<span class="page-actions"><button class="button button-quiet-danger" type="button" data-action="reject" data-id="${payout.id}">Reject</button><button class="button button-primary" type="button" data-action="pay" data-id="${payout.id}">Mark as paid</button></span>` },
      ])}${pagination(result, parameters)}` : emptyState('payout', 'No payouts here', 'Requests from publishers appear on this page.')}</section>
    </div>`);
    bindPageSize(parameters);
  };

  const resolve = (button, status) => {
    const payout = payouts.find((item) => item.id === button.dataset.id);
    const paid = status === 'paid';
    formDialog(paid ? 'Mark as paid' : 'Reject payout', html`
      <dl class="details"><div><dt>Amount</dt><dd>${formatMoney(payout.amount_micros, payout.currency)}</dd></div><div><dt>${labelize(payout.method)}</dt><dd>${payout.details}</dd></div></dl>
      ${paid && field('Transfer reference', html`<input name="reference" maxlength="200" autocomplete="off">`, 'The publisher sees it.')}
      ${field(paid ? 'Note' : 'Reason', html`<input name="note" maxlength="500" autocomplete="off"${!paid && html` required`}>`, paid ? 'Optional.' : 'The publisher sees it. The amount returns to the balance.')}`, {
      action: paid ? 'Mark as paid' : 'Reject payout',
      danger: !paid,
      submit: async (data) => {
        await request(endpoint(api.admin_payout_template, payout.id), { method: 'PATCH', json: { status, reference: data.get('reference')?.trim() || null, note: data.get('note').trim() || null } });
        toast(paid ? 'Payout recorded.' : 'Payout rejected.', 'ok');
        await refresh();
      },
    });
  };
  await refresh();
  onAction(query('#app'), { pay: (button) => resolve(button, 'paid'), reject: (button) => resolve(button, 'rejected') });
}

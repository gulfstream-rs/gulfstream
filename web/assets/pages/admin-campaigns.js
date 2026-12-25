import { request } from '../core/api.js';
import { config, endpoint, withQuery } from '../core/config.js';
import { labelize, onAction, query, renderPage } from '../core/dom.js';
import { MICROS, formatCompact, formatMoney, formatPercent, parseMoney } from '../core/format.js';
import { html } from '../core/html.js';
import { formDialog } from '../components/dialog.js';
import { attempt, toast } from '../components/feedback.js';
import { icon } from '../components/icon.js';
import { badge, bindPageSize, chips, emptyState, field, pageHeader, pagination, readParameters, select, table } from '../components/ui.js';

const { api, options } = config;
const DEFAULTS = { name: '', advertiser: '', kind: 'direct', status: 'active', placements: ['pre_roll'], cpm_micros: null, skip_after_seconds: 5, countries: [], devices: [], weight: 1 };
const KINDS = { direct: 'Own video ad', vast: 'Ad network (VAST tag)' };

const amount = (micros) => (micros === null || micros === undefined ? '' : micros / MICROS);
const integer = (value) => (value === '' ? null : Number.parseInt(value, 10));

/** ISO timestamp as the local value of a `datetime-local` field, and back. */
function toLocal(value) {
  if (!value) return '';
  const date = new Date(value);
  return new Date(date - date.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}
const fromLocal = (value) => (value ? new Date(value).toISOString() : null);

const checks = (legend, name, values, selected) => html`<fieldset><legend>${legend}</legend>${values.map((value) => html`<label class="check"><input type="checkbox" name="${name}" value="${value}"${selected.includes(value) && html` checked`}>${labelize(value)}</label>`)}</fieldset>`;

function openEditor(campaign, onSaved) {
  const value = campaign ?? DEFAULTS;
  const { currency } = config.monetization;
  const money = (label, name, micros, hint, required) => field(`${label}, ${currency}`, html`<input name="${name}" type="number" inputmode="decimal" min="0" step="0.001" value="${amount(micros)}"${required && html` required`}>`, hint);
  const dialog = formDialog(campaign ? 'Edit campaign' : 'New campaign', html`
    <div class="form-row">${field('Name', html`<input name="name" value="${value.name}" maxlength="200" required>`, 'Only administrators see it.')}${field('Advertiser', html`<input name="advertiser" value="${value.advertiser}" maxlength="200" required>`, 'Viewers see it during the ad.')}</div>
    <div class="form-row">${field('Type', select('kind', options.campaign_kinds, value.kind, { label: (kind) => KINDS[kind] ?? labelize(kind) }))}${field('Status', select('status', options.campaign_statuses, value.status))}</div>
    <div class="form" data-kind="direct">${field('Video address', html`<input name="creative_url" type="url" value="${value.creative_url}" placeholder="https://cdn.example.com/ad.mp4">`, 'MP4 file reachable by every viewer.')}${field('Page opened by a click', html`<input name="click_url" type="url" value="${value.click_url}" placeholder="https://example.com">`)}</div>
    <div class="form" data-kind="vast">${field('VAST tag address', html`<input name="vast_url" type="url" value="${value.vast_url}" placeholder="https://ads.example.com/vast?cb=[CACHEBUSTING]">`, 'The network must allow requests from this site (CORS). [CACHEBUSTING], [TIMESTAMP] and [PAGEURL] are filled in.')}</div>
    <div class="form-row">${money('Price per 1,000 views', 'cpm', value.cpm_micros, null, true)}${money('Total budget', 'budget', value.budget_micros, 'Empty for no limit.')}${money('Daily budget', 'daily_budget', value.daily_budget_micros, 'Empty for no limit.')}</div>
    ${checks('Placement', 'placements', options.ad_placements, value.placements)}
    <div class="form-row">
      ${field('Skippable after, s', html`<input name="skip_after_seconds" type="number" inputmode="numeric" min="0" value="${value.skip_after_seconds}">`, 'Empty: cannot be skipped.')}
      ${field('Per viewer and day', html`<input name="frequency_cap_per_day" type="number" inputmode="numeric" min="1" value="${value.frequency_cap_per_day}">`, 'Empty for no limit.')}
      ${field('Weight', html`<input name="weight" type="number" inputmode="numeric" min="1" value="${value.weight}" required>`, 'Higher is shown more often.')}
    </div>
    ${field('Countries', html`<input name="countries" value="${value.countries.join(', ')}" placeholder="US, DE, JP" autocapitalize="characters">`, 'Two-letter codes. Empty for all countries.')}
    ${checks('Devices (none selected means all)', 'devices', options.devices, value.devices)}
    <div class="form-row">${field('Starts', html`<input name="starts_at" type="datetime-local" value="${toLocal(value.starts_at)}">`)}${field('Ends', html`<input name="ends_at" type="datetime-local" value="${toLocal(value.ends_at)}">`)}</div>`, {
    action: campaign ? 'Save campaign' : 'Create campaign',
    wide: true,
    submit: async (data) => {
      const direct = data.get('kind') === 'direct';
      const text = (name) => data.get(name).trim() || null;
      const json = {
        name: data.get('name'),
        advertiser: data.get('advertiser'),
        kind: data.get('kind'),
        status: data.get('status'),
        placements: data.getAll('placements'),
        creative_url: direct ? text('creative_url') : null,
        click_url: direct ? text('click_url') : null,
        vast_url: direct ? null : text('vast_url'),
        cpm_micros: parseMoney(data.get('cpm')),
        budget_micros: parseMoney(data.get('budget')),
        daily_budget_micros: parseMoney(data.get('daily_budget')),
        skip_after_seconds: integer(data.get('skip_after_seconds')),
        frequency_cap_per_day: integer(data.get('frequency_cap_per_day')),
        weight: integer(data.get('weight')),
        countries: data.get('countries').toUpperCase().split(/[\s,;]+/).filter(Boolean),
        devices: data.getAll('devices'),
        starts_at: fromLocal(data.get('starts_at')),
        ends_at: fromLocal(data.get('ends_at')),
      };
      await (campaign
        ? request(endpoint(api.admin_campaign_template, campaign.id), { method: 'PUT', json })
        : request(api.admin_campaigns, { method: 'POST', json }));
      toast('Campaign saved.', 'ok');
      await onSaved();
    },
  });

  const kind = query('[name="kind"]', dialog);
  const showKind = () => dialog.querySelectorAll('[data-kind]').forEach((group) => {
    const visible = group.dataset.kind === kind.value;
    group.hidden = !visible;
    query('input', group).required = visible;
  });
  kind.addEventListener('change', showKind);
  showKind();
}

export default async function showCampaigns() {
  const parameters = readParameters('status', 'page', 'page_size');
  const refresh = async () => {
    const result = await request(withQuery(api.admin_campaigns, parameters));
    const create = html`<button class="button button-primary" type="button" data-action="create">${icon('plus')}New campaign</button>`;
    renderPage(html`<div class="page">
      ${pageHeader('Campaigns', { subtitle: 'Ads shown in the videos of approved publishers.', actions: result.total > 0 && create })}
      ${chips('status', options.campaign_statuses, parameters.status, { parameters })}
      <section class="panel">${result.items.length ? html`${table(result.items, [
        { label: 'Campaign', value: (campaign) => html`${campaign.name}<small>${campaign.advertiser}, ${KINDS[campaign.kind] ?? labelize(campaign.kind)}</small>` },
        { label: 'Status', value: (campaign) => badge(campaign.status) },
        { label: 'Per 1,000', numeric: true, value: (campaign) => formatMoney(campaign.cpm_micros) },
        { label: 'Ads seen', numeric: true, value: (campaign) => formatCompact(campaign.delivery.impressions) },
        { label: 'Clicks', numeric: true, value: (campaign) => formatPercent(campaign.delivery.clicks, campaign.delivery.impressions, 1) },
        { label: 'Spent', numeric: true, value: (campaign) => html`${formatMoney(campaign.delivery.gross_micros)}${campaign.budget_micros !== null && html`<small>of ${formatMoney(campaign.budget_micros)}</small>`}` },
        { label: '', value: (campaign) => html`<button class="button" type="button" data-action="edit" data-id="${campaign.id}">Edit</button>` },
      ])}${pagination(result, parameters)}` : emptyState('campaign', parameters.status ? 'No campaigns with this status' : 'Create your first campaign', 'Sell video ads yourself or connect an ad network. Nothing is shown to viewers without a campaign.', create)}</section>
    </div>`);
    bindPageSize(parameters);
  };
  await refresh();
  onAction(query('#app'), {
    create: () => openEditor(null, refresh),
    edit: (button) => attempt(button, async () => openEditor(await request(endpoint(api.admin_campaign_template, button.dataset.id)), refresh)),
  });
}

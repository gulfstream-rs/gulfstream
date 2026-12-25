import { config } from './config.js';

const { date_locale: locale, time_zone: timeZone } = config.presentation;
const zone = timeZone ? { timeZone } : {};
const number = new Intl.NumberFormat(locale);
const compact = new Intl.NumberFormat(locale, { notation: 'compact', maximumFractionDigits: 1 });
const dateTime = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', ...zone });
const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', ...zone });
// Reporting days are UTC days, whatever the display time zone.
const day = new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric', timeZone: 'UTC' });
const relative = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
const regions = new Intl.DisplayNames([locale], { type: 'region' });

export const MICROS = 1_000_000;

export const formatNumber = (value) => number.format(value ?? 0);
export const formatCompact = (value) => (Math.abs(value) < 10_000 ? number.format(value ?? 0) : compact.format(value));
export const formatDateTime = (value) => (value ? dateTime.format(new Date(value)) : '–');
export const formatDate = (value) => (value ? date.format(new Date(value)) : '–');
export const formatDay = (value) => day.format(new Date(`${value}T00:00:00Z`));
export const formatCount = (value, one, many) => `${formatCompact(value)} ${value === 1 ? one : many}`;
export const formatPercent = (part, whole, digits = 0) => `${(whole > 0 ? (part / whole) * 100 : 0).toFixed(digits)}%`;

export function formatRelative(value) {
  const seconds = (new Date(value) - Date.now()) / 1000;
  for (const [unit, size] of [['year', 31_536_000], ['month', 2_592_000], ['day', 86_400], ['hour', 3600], ['minute', 60]]) {
    if (Math.abs(seconds) >= size) return relative.format(Math.trunc(seconds / size), unit);
  }
  return relative.format(0, 'second');
}

export function formatBytes(value) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  let amount = Math.max(0, Number(value) || 0);
  let unit = 0;
  while (amount >= 1024 && unit < units.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount >= 100 || unit === 0 ? Math.round(amount) : amount.toFixed(1)} ${units[unit]}`;
}

/** `1:02:03` for media lengths. */
export function formatDuration(milliseconds) {
  if (milliseconds === null || milliseconds === undefined) return '–';
  const total = Math.round(milliseconds / 1000);
  const parts = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  if (!parts[0]) parts.shift();
  return parts.map((part, index) => (index ? String(part).padStart(2, '0') : part)).join(':');
}

/** `3 h 20 min` for accumulated watch time. */
export function formatWatchTime(milliseconds) {
  const minutes = Math.floor((milliseconds ?? 0) / 60_000);
  if (minutes < 1) return `${Math.round((milliseconds ?? 0) / 1000)} s`;
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return hours < 100 ? `${hours} h ${minutes % 60} min` : `${formatCompact(hours)} h`;
}

const moneyFormatters = new Map();
export function formatMoney(micros, currency = config.monetization?.currency, digits = 2) {
  const key = `${currency}:${digits}`;
  if (!moneyFormatters.has(key)) {
    moneyFormatters.set(key, new Intl.NumberFormat(locale, { style: 'currency', currency, minimumFractionDigits: Math.min(2, digits), maximumFractionDigits: digits }));
  }
  return moneyFormatters.get(key).format((micros ?? 0) / MICROS);
}

export function countryName(code) {
  if (!code || code === 'ZZ') return 'Unknown';
  try {
    return regions.of(code) ?? code;
  } catch {
    return code;
  }
}

/** ISO day `offset` days from today in UTC. */
export function isoDay(offset = 0) {
  return new Date(Date.now() + offset * 86_400_000).toISOString().slice(0, 10);
}

/** Micros of a decimal amount typed by a person, or `null` when empty. */
export function parseMoney(text) {
  const value = String(text ?? '').trim();
  return value === '' ? null : Math.round(Number(value) * MICROS);
}

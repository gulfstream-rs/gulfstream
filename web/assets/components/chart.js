import { render } from '../core/dom.js';
import { formatDay } from '../core/format.js';
import { html } from '../core/html.js';

const HEIGHT = 220;
const MARGIN = { top: 14, right: 6, bottom: 26, left: 6 };

/** Rounds a maximum up so that half of it is a round number too. */
function niceMaximum(value) {
  if (value <= 0) return 2;
  const power = 10 ** Math.floor(Math.log10(value));
  return [2, 4, 10, 20].map((step) => step * power).find((step) => step >= value);
}

/**
 * Area chart of daily values that follows the size of its container.
 * `points`: `[{ day, value }]`.
 */
export function areaChart(container, points, { label, format }) {
  const total = points.reduce((sum, point) => sum + point.value, 0);
  const maximum = niceMaximum(Math.max(...points.map((point) => point.value)));

  const draw = () => {
    const width = Math.max(240, container.clientWidth);
    const plot = { width: width - MARGIN.left - MARGIN.right, height: HEIGHT - MARGIN.top - MARGIN.bottom };
    const x = (index) => MARGIN.left + (points.length > 1 ? (index / (points.length - 1)) * plot.width : plot.width / 2);
    const y = (value) => MARGIN.top + plot.height - (value / maximum) * plot.height;
    const line = points.map((point, index) => `${index ? 'L' : 'M'}${x(index).toFixed(1)} ${y(point.value).toFixed(1)}`).join('');
    const base = MARGIN.top + plot.height;
    const area = `${line}L${x(points.length - 1).toFixed(1)} ${base}L${x(0).toFixed(1)} ${base}Z`;
    const every = Math.ceil(points.length / Math.max(2, Math.floor(width / 90)));
    render(container, html`<svg class="chart" viewBox="0 0 ${width} ${HEIGHT}" role="img" aria-label="${label}: ${format(total)} from ${formatDay(points[0].day)} to ${formatDay(points.at(-1).day)}">
      <defs><linearGradient id="chart-fill" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="chart-stop-top"/><stop offset="1" class="chart-stop-bottom"/></linearGradient></defs>
      ${[0.5, 1].map((part) => html`<line class="chart-grid" x1="${MARGIN.left}" x2="${width - MARGIN.right}" y1="${y(maximum * part)}" y2="${y(maximum * part)}"/><text class="chart-scale" x="${MARGIN.left}" y="${y(maximum * part) - 4}">${format(maximum * part)}</text>`)}
      <line class="chart-axis" x1="${MARGIN.left}" x2="${width - MARGIN.right}" y1="${base}" y2="${base}"/>
      <path d="${area}" fill="url(#chart-fill)"/><path class="chart-line" d="${line}"/>
      ${points.map((point, index) => index % every === 0 && html`<text class="chart-day" x="${x(index)}" y="${HEIGHT - 6}" text-anchor="${index === 0 ? 'start' : index > points.length - 1 - every / 2 ? 'end' : 'middle'}">${formatDay(point.day)}</text>`)}
      <g class="chart-cursor" visibility="hidden"><line y1="${MARGIN.top}" y2="${base}"/><circle r="4.5"/></g>
    </svg><output class="chart-tip" hidden></output>`);

    const svg = container.querySelector('svg');
    const cursor = container.querySelector('.chart-cursor');
    const tip = container.querySelector('.chart-tip');
    svg.addEventListener('pointermove', (event) => {
      const bounds = svg.getBoundingClientRect();
      const ratio = ((event.clientX - bounds.left) * (width / bounds.width) - MARGIN.left) / plot.width;
      const index = Math.min(points.length - 1, Math.max(0, Math.round(ratio * (points.length - 1))));
      const point = points[index];
      cursor.setAttribute('visibility', 'visible');
      cursor.setAttribute('transform', `translate(${x(index)} 0)`);
      cursor.querySelector('circle').setAttribute('cy', y(point.value));
      tip.hidden = false;
      tip.textContent = `${formatDay(point.day)} · ${format(point.value)}`;
      const half = tip.offsetWidth / 2;
      tip.style.left = `${Math.min(bounds.width - half, Math.max(half, (x(index) / width) * bounds.width))}px`;
    });
    svg.addEventListener('pointerleave', () => {
      cursor.setAttribute('visibility', 'hidden');
      tip.hidden = true;
    });
  };

  let width = 0;
  new ResizeObserver(() => {
    if (container.clientWidth === width || !container.isConnected) return;
    width = container.clientWidth;
    draw();
  }).observe(container);
}

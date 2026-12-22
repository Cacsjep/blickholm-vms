// <ak-chart>: figures over time or over names, as bars or lines. One or several series, stacked
// or side by side in one scale, with a legend that carries each series' total, a tooltip, an
// average line, a mark on the peak, a slider that zooms into a part, and a picture to save.
// The plot is drawn on a canvas, so two thousand bars cost nothing; the legend, the tooltip and
// the slider's handles are elements that the keyboard reaches.
import { Base, define, esc, fire, sheet } from '../core/dom.js';

const styles = sheet(`
  :host { display: flex; flex-direction: column; gap: 6px; height: 300px; min-width: 0; color: var(--text); font: 12px var(--font);
    --s1: var(--chart-1, #338ced); --s2: var(--chart-2, #e76624); --s3: var(--chart-3, #00a888); --s4: var(--chart-4, #d28e05);
    --s5: var(--chart-5, #e24d8b); --s6: var(--chart-6, #0aac23); --s7: var(--chart-7, #9887ef); --s8: var(--chart-8, #eb6263); }
  :host([hidden]) { display: none; }
  .legend { display: flex; flex-wrap: wrap; gap: 4px 6px; min-height: var(--ctl-xs); align-items: center; }
  .legend:empty { display: none; }
  .key { all: unset; box-sizing: border-box; height: var(--ctl-xs); padding: 0 10px; border-radius: calc(var(--ctl-xs) / 2); display: inline-flex; align-items: center; gap: 7px; cursor: pointer; color: var(--text); font: 12px var(--font); white-space: nowrap; transition: background var(--t1) var(--ease); }
  .key:hover { background: var(--surface-hover); }
  .key:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .key[aria-pressed=false] { color: var(--sec); }
  .key[aria-pressed=false] i { opacity: 0.25; }
  .key[aria-pressed=false] .n { text-decoration: line-through; }
  .key.still { cursor: default; }
  .key.still:hover { background: none; }
  .key i { width: 10px; height: 10px; border-radius: 3px; background: var(--c); flex: none; }
  .key i.dash { height: 0; border-radius: 0; background: none; border-top: 2px dashed var(--c); width: 14px; }
  .key b { font-weight: 600; font-variant-numeric: tabular-nums; }
  .key .sub { color: var(--sec); font-variant-numeric: tabular-nums; }
  .plot { position: relative; flex: 1; min-height: 60px; }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; display: block; }
  .plot canvas { outline: 0; border-radius: 6px; }
  .plot canvas:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .tip { position: absolute; top: 0; left: 0; z-index: 2; pointer-events: none; min-width: 120px; max-width: 280px; padding: 8px 10px; border-radius: 10px; background: var(--surface); box-shadow: var(--shadow); font: 12px var(--font); color: var(--text); }
  .tip[hidden] { display: none; }
  .tip .at { color: var(--sec); margin-bottom: 4px; white-space: nowrap; }
  .tip .ln { display: flex; align-items: center; gap: 7px; white-space: nowrap; }
  .tip .ln i { width: 8px; height: 8px; border-radius: 2px; background: var(--c); flex: none; }
  .tip .ln i.dash { height: 0; border-radius: 0; background: none; border-top: 2px dashed var(--c); width: 12px; }
  .tip .ln span { flex: 1; overflow: hidden; text-overflow: ellipsis; }
  .tip .ln b { font-weight: 600; font-variant-numeric: tabular-nums; margin-left: 12px; }
  .tip .sum { border-top: 1px solid var(--sep); margin-top: 4px; padding-top: 4px; }
  .note { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; color: var(--sec); font: 13px var(--font); pointer-events: none; }
  .note[hidden] { display: none; }
  .zoom { position: relative; height: 30px; flex: none; touch-action: none; user-select: none; border-radius: 8px; background: var(--field); overflow: hidden; }
  .zoom[hidden] { display: none; }
  .win { position: absolute; top: 0; bottom: 0; box-sizing: border-box; border: 2px solid var(--accent); border-radius: 8px; background: color-mix(in srgb, var(--accent) 12%, transparent); cursor: grab; outline: 0; }
  .win:focus-visible { background: color-mix(in srgb, var(--accent) 28%, transparent); }
  .grip { all: unset; position: absolute; top: 0; bottom: 0; width: 14px; cursor: ew-resize; }
  .grip::after { content: ''; position: absolute; top: 8px; bottom: 8px; left: 5px; width: 4px; border-radius: 2px; background: var(--accent); }
  .grip.a { left: -8px; }
  .grip.b { right: -8px; }
  .grip:focus-visible::after { background: var(--text); }
  .said { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
`);

const MOST_COLOURS = 8;
const figure = (n, decimals) => {
  if (n === null || n === undefined || Number.isNaN(n)) return '';
  const d = decimals ?? (Math.abs(n) >= 100 || Number.isInteger(n) ? 0 : Math.abs(n) >= 10 ? 1 : 2);
  return n.toLocaleString('en-GB', { minimumFractionDigits: decimals ?? 0, maximumFractionDigits: d });
};

/** Steps of an axis that read well: 1, 2 or 5 times a power of ten. */
function steps(max, most) {
  if (!(max > 0)) return { step: 1, top: 1 };
  const raw = max / Math.max(1, most);
  const pow = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * pow).find((s) => s >= raw) || 10 * pow;
  return { step, top: Math.ceil(max / step - 1e-9) * step };
}

export class Chart extends Base {
  static describe = {
    tag: 'ak-chart',
    kind: 'element',
    purpose: 'Figures over time or over names, as bars or lines: one or several series in one scale, stacked or not, with a legend that carries each series\' total, a tooltip, an average line, a mark on the peak, a slider that zooms into a part, a second series on a time axis of its own for comparing two spans, and a picture to save. Drawn on a canvas: thousands of bars are fine.',
    level: 'viewer',
    crate: 'none',
    routes: [],
    attributes: [
      { name: 'type', type: '"bar" | "line"', default: 'bar', description: 'Bars or lines.' },
      { name: 'stacked', type: 'boolean', description: 'The series are laid on each other, so the height is their sum. For figures that add up (counts). Without it bars stand side by side and lines cross. Do not stack averages.' },
      { name: 'time', type: 'boolean', description: 'The places along the bottom (`data.x`) are times in milliseconds since 1970. They are labelled as times of the day and days, as fits the span that is seen.' },
      { name: 'time-zone', type: 'string', description: 'The time zone the times are shown in, such as "Europe/Vienna". Without it the browser\'s. A camera\'s figures are usually meant in the camera\'s zone, which may not be the viewer\'s.' },
      { name: 'unit', type: 'string', description: 'Stands after every figure: "km/h", "s".' },
      { name: 'decimals', type: 'number', description: 'Digits after the point in the legend and the tooltip. Without it as many as the size of the figure needs.' },
      { name: 'total', type: '"sum" | "mean" | "none"', default: 'sum', description: 'The figure each legend entry carries, over the part that is seen: the sum of the series, its mean, or none.' },
      { name: 'average', type: 'boolean', description: 'A dashed line at the mean of what the chart draws as its height: the sum of the shown series when stacked or with one series, else nothing.' },
      { name: 'peak', type: 'boolean', description: 'A mark with its figure on the highest place of the same sum.' },
      { name: 'zoom', type: 'boolean', description: 'A slider under the chart with the whole data in small. Its window is the part the chart shows: drag the window, drag its ends, or use the arrow keys on them. Two presses on it show all again.' },
      { name: 'no-legend', type: 'boolean', description: 'No legend. For one series whose name stands elsewhere.' },
      { name: 'loading', type: 'boolean', description: 'The data is being read: the chart is dimmed and says so.' },
      { name: 'empty-text', type: 'string', default: 'Nothing to show', description: 'What stands in the chart when there are no figures.' },
      { name: 'label', type: 'string', default: 'Chart', description: 'The accessible name.' },
    ],
    properties: [
      { name: 'data', type: '{ x: (number | string)[], series: Series[] }', description: 'The figures. `x` names the places along the bottom: times in milliseconds with `time`, else texts or numbers shown as they are. Series: { id, label, values: (number | null)[], color? }. `values` has one figure per place, 0 or more; null is a place without a figure (a gap in a line, no bar). Without `color` a series takes the next of eight colours by its place in the list, so a series keeps its colour when others are hidden; a ninth and later are grey: fold them into "Other" before. Setting data with as many places as before keeps the zoom, else all is shown.' },
      { name: 'compare', type: '{ label, x: (number | string)[], values: (number | null)[], color? } | null', description: 'One more series with places of its own, drawn as a dashed line across the whole width over what is seen: its first figure at the left edge, its last at the right. For laying another span of time over this one (yesterday over today). It shares the scale of the figures and has its own labels under the chart\'s. The app chooses the span and sets it again when the zoom changes.' },
      { name: 'range', type: '[number, number] | null', description: 'The part that is seen, as the first and the last place (counted from 0) of `data.x`. null is all.' },
      { name: 'hidden', type: 'string[]', description: 'The ids of the series the user switched off in the legend.' },
      { name: 'format', type: '((value: number) => string) | null', description: 'Writes a figure for the legend, the tooltip and the scale in the app\'s own way, such as a duration. Without it the number with `decimals` and `unit`.' },
    ],
    methods: [
      { name: 'png({ title, width, height, scale })', returns: 'Promise<Blob>', description: 'The chart as it is seen now as a PNG, with a title above it and the legend below. Without width and height the size on the page; scale 2 without it.' },
      { name: 'reset()', description: 'Shows all of the data again.' },
    ],
    events: [
      { name: 'rangechange', detail: '{ from, to, all }', description: 'The part that is seen changed, by the slider or by code: first and last place, and whether that is everything. Comes while the user drags.' },
      { name: 'serieschange', detail: 'string[]', description: 'The user switched a series on or off in the legend. The detail is `hidden`.' },
      { name: 'pick', detail: '{ index, x }', description: 'The user pressed on a place of the chart.' },
    ],
    slots: [],
    parts: [],
    states: ['bars of one series', 'stacked bars with a legend', 'bars side by side', 'lines', 'stacked lines', 'with average and peak', 'with a zoom slider', 'compared with another span', 'names instead of times', 'two thousand bars', 'being read', 'nothing to show'],
    keyboard: 'Tab reaches the legend entries (Enter or Space switches a series), the chart (arrow keys walk from place to place and say its figures, Home and End jump, Escape hides the tooltip) and the slider: its window (arrow keys move it) and both ends (arrow keys change them; with Shift in larger steps).',
    example: '<ak-chart time stacked zoom unit="objects"></ak-chart>',
  };

  static observedAttributes = ['type', 'stacked', 'time', 'time-zone', 'unit', 'decimals', 'total', 'average', 'peak', 'zoom', 'no-legend', 'loading', 'empty-text', 'label'];

  #data = { x: [], series: [] };
  #compare = null;
  #range = null; // [from, to] or null for all
  #hidden = new Set();
  #format = null;
  #at = -1; // the place under the pointer or the keyboard
  #$ = null;
  #watch = null;
  #theme = null;
  #frame = 0;
  #lay = null; // what the last drawing worked out: where the places lie
  #drag = null;

  constructor() {
    super();
    const root = this.attachShadow({ mode: 'open' });
    root.adoptedStyleSheets = [styles()];
    root.innerHTML = '<div class="legend"></div><div class="plot"><canvas tabindex="0" role="img"></canvas><div class="tip" hidden></div><div class="note" hidden></div></div><div class="zoom" hidden><canvas aria-hidden="true"></canvas><div class="win" tabindex="0" role="group" aria-label="The part that is shown"><button class="grip a" role="slider" aria-label="Start of the part that is shown"></button><button class="grip b" role="slider" aria-label="End of the part that is shown"></button></div></div><span class="said" aria-live="polite"></span>';
    const $ = (this.#$ = { legend: root.querySelector('.legend'), plot: root.querySelector('.plot'), canvas: root.querySelector('.plot canvas'), tip: root.querySelector('.tip'), note: root.querySelector('.note'), zoom: root.querySelector('.zoom'), mini: root.querySelector('.zoom canvas'), win: root.querySelector('.win'), said: root.querySelector('.said') });
    $.legend.addEventListener('click', (e) => {
      const key = e.target.closest('.key[data-id]');
      if (key) this.#toggle(key.dataset.id);
    });
    $.canvas.addEventListener('pointermove', (e) => this.#point(this.#placeAt(e)));
    $.canvas.addEventListener('pointerleave', () => this.#point(-1));
    $.canvas.addEventListener('blur', () => this.#point(-1));
    $.canvas.addEventListener('click', (e) => {
      const i = this.#placeAt(e);
      if (i >= 0) fire(this, 'pick', { index: i, x: this.#data.x[i] });
    });
    $.canvas.addEventListener('keydown', (e) => this.#key(e));
    $.zoom.addEventListener('pointerdown', (e) => this.#zoomDown(e));
    $.zoom.addEventListener('pointermove', (e) => this.#zoomMove(e));
    $.zoom.addEventListener('pointerup', (e) => this.#zoomUp(e));
    $.zoom.addEventListener('pointercancel', (e) => this.#zoomUp(e));
    $.zoom.addEventListener('dblclick', () => this.reset());
    $.zoom.addEventListener('keydown', (e) => this.#zoomKey(e));
  }

  connectedCallback() {
    if (!this.#watch && globalThis.ResizeObserver) {
      this.#watch = new ResizeObserver(() => this.#later());
      this.#watch.observe(this.#$.plot);
      this.#watch.observe(this.#$.zoom);
    }
    // The colours come from the theme: draw again when it changes.
    if (!this.#theme && globalThis.MutationObserver) {
      this.#theme = new MutationObserver(() => this.#later());
      this.#theme.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    }
    this.#paint();
  }

  disconnectedCallback() {
    this.#watch?.disconnect();
    this.#theme?.disconnect();
    this.#watch = this.#theme = null;
    cancelAnimationFrame(this.#frame);
    this.#frame = 0;
  }

  attributeChangedCallback(name, old, now) {
    if (old !== now && this.isConnected) this.#paint();
  }

  // ---------- what other code uses

  get data() { return this.#data; }
  set data(d) {
    const x = Array.isArray(d?.x) ? d.x : [];
    const series = (Array.isArray(d?.series) ? d.series : []).map((s, i) => ({ id: String(s.id ?? `s${i + 1}`), label: String(s.label ?? s.id ?? `Series ${i + 1}`), values: Array.isArray(s.values) ? s.values : [], color: s.color || '' }));
    if (x.length !== this.#data.x.length) this.#range = null;
    this.#data = { x, series };
    this.#at = -1;
    this.#paint();
  }
  get compare() { return this.#compare; }
  set compare(c) {
    this.#compare = c && Array.isArray(c.values) && c.values.length ? { label: String(c.label ?? 'Compared'), x: Array.isArray(c.x) ? c.x : [], values: c.values, color: c.color || '' } : null;
    this.#paint();
  }
  get range() { return this.#range ? [...this.#range] : null; }
  set range(r) { this.#setRange(r); }
  get hidden() { return [...this.#hidden]; }
  set hidden(ids) {
    this.#hidden = new Set((Array.isArray(ids) ? ids : []).map(String));
    this.#paint();
  }
  get format() { return this.#format; }
  set format(f) {
    this.#format = typeof f === 'function' ? f : null;
    this.#paint();
  }

  reset() { this.#setRange(null); }

  png({ title = '', width, height, scale = 2 } = {}) {
    const w = Math.round(width || this.clientWidth || 800);
    const plotH = Math.round(height || this.#$.plot.clientHeight || 300);
    const keys = this.#keys();
    const top = title ? 34 : 10;
    const c = document.createElement('canvas');
    const g = c.getContext('2d');
    const col = this.#colours();
    // The legend below the plot, broken into lines that fit.
    g.font = `12px ${col.font}`;
    const items = keys.filter((k) => !k.off).map((k) => ({ ...k, text: k.total ? `${k.label}  ${k.total}` : k.label }));
    const lines = [[]];
    let used = 0;
    for (const it of items) {
      const wide = 26 + g.measureText(it.text).width + 16;
      if (used + wide > w - 24 && lines.at(-1).length) { lines.push([]); used = 0; }
      lines.at(-1).push({ ...it, wide });
      used += wide;
    }
    const legendH = items.length ? lines.length * 22 + 8 : 0;
    const h = top + plotH + legendH + 10;
    c.width = w * scale;
    c.height = h * scale;
    g.scale(scale, scale);
    g.fillStyle = col.back;
    g.fillRect(0, 0, w, h);
    if (title) {
      g.fillStyle = col.text;
      g.font = `600 15px ${col.font}`;
      g.textBaseline = 'middle';
      g.fillText(title, 12, 18);
    }
    g.save();
    g.translate(0, top);
    this.#draw(g, w, plotH, col, -1);
    g.restore();
    g.font = `12px ${col.font}`;
    g.textBaseline = 'middle';
    lines.forEach((line, n) => {
      let x = 12;
      const y = top + plotH + 8 + n * 22 + 11;
      for (const it of line) {
        g.fillStyle = g.strokeStyle = it.color;
        if (it.dash) { g.setLineDash([4, 3]); g.lineWidth = 2; g.beginPath(); g.moveTo(x, y); g.lineTo(x + 14, y); g.stroke(); g.setLineDash([]); }
        else g.fillRect(x + 2, y - 5, 10, 10);
        g.fillStyle = col.text;
        g.fillText(it.text, x + 20, y);
        x += it.wide;
      }
    });
    return new Promise((ok, fail) => c.toBlob((b) => (b ? ok(b) : fail(new Error('The picture could not be made'))), 'image/png'));
  }

  // ---------- figures

  #n() { return this.#data.x.length; }
  #span() {
    const n = this.#n();
    if (!n) return [0, -1];
    const r = this.#range;
    return r ? [Math.max(0, Math.min(n - 1, r[0])), Math.max(0, Math.min(n - 1, r[1]))] : [0, n - 1];
  }
  #shown() { return this.#data.series.map((s, i) => ({ ...s, i })).filter((s) => !this.#hidden.has(s.id)); }
  #bars() { return this.getAttribute('type') !== 'line'; }
  #stacked() { return this.hasAttribute('stacked'); }
  /** Whether the chart's height is one figure per place: one series, or several laid on each other. */
  #summed() { return this.#stacked() || this.#shown().length === 1; }
  #sumAt(i, shown = this.#shown()) {
    let sum = null;
    for (const s of shown) { const v = s.values[i]; if (typeof v === 'number' && !Number.isNaN(v)) sum = (sum ?? 0) + Math.max(0, v); }
    return sum;
  }

  #say(v, bare) {
    if (v === null || v === undefined) return '';
    if (this.#format) return String(this.#format(v));
    const decimals = this.hasAttribute('decimals') ? Math.max(0, Math.min(6, Number(this.getAttribute('decimals')) || 0)) : undefined;
    const unit = this.getAttribute('unit');
    return figure(v, decimals) + (unit && !bare ? ` ${unit}` : '');
  }

  /** A place's name: a time written for the span that is seen, or the text as it is. */
  #name(x, spanMs, long) {
    if (!this.hasAttribute('time') || typeof x !== 'number') return String(x ?? '');
    const zone = this.getAttribute('time-zone') || undefined;
    const d = new Date(x);
    const opt = long ? { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } : spanMs <= 36 * 3600e3 ? { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } : spanMs <= 8 * 86400e3 ? { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } : { day: 'numeric', month: 'short' };
    try { return new Intl.DateTimeFormat('en-GB', { ...opt, timeZone: zone }).format(d); } catch { return new Intl.DateTimeFormat('en-GB', opt).format(d); }
  }

  /**
   * The places that lie on round times of the day in the chart's time zone (every quarter, every
   * hour, every day ...), far enough apart for a name each. null when the places are no times or
   * none of them is round.
   */
  #roundTimes(from, to, leastMs) {
    const x = this.#data.x;
    if (!this.hasAttribute('time') || typeof x[from] !== 'number' || to - from < 2) return null;
    const zone = this.getAttribute('time-zone') || undefined;
    let parts;
    try { parts = new Intl.DateTimeFormat('en-GB', { timeZone: zone, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric', hourCycle: 'h23' }); } catch { return null; }
    // The time of the clock on the wall there, as if it were UTC.
    const wall = (ms) => { const p = Object.fromEntries(parts.formatToParts(new Date(ms)).map((q) => [q.type, Number(q.value)])); return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second); };
    const M = 60e3;
    const step = [5 * M, 15 * M, 30 * M, 60 * M, 120 * M, 180 * M, 360 * M, 720 * M, 1440 * M, 2880 * M, 7 * 1440 * M].find((s) => s >= leastMs) || 14 * 1440 * M;
    const days = step >= 1440 * M;
    const day = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: zone });
    const hour = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: zone });
    const out = [];
    for (let i = from; i <= to; i++) {
      const at = wall(x[i]);
      if (at % step !== 0) continue;
      // At midnight the day is named, so a span over several days can be read.
      out.push({ i, text: days || at % (1440 * M) === 0 ? day.format(new Date(x[i])) : hour.format(new Date(x[i])) });
    }
    return out.length ? out : null;
  }

  #colours() {
    const css = getComputedStyle(this);
    const v = (name, or) => css.getPropertyValue(name).trim() || or;
    const series = [];
    for (let i = 1; i <= MOST_COLOURS; i++) series.push(v(`--s${i}`, '#888'));
    return { series, text: v('--text', '#fff'), sec: v('--sec', '#a1a1a8'), sep: v('--sep', '#26262a'), back: v('--group', '#141416'), accent: v('--accent', '#ffcc33'), font: v('--font', 'sans-serif') };
  }
  #colourOf(s, col) { return s.color || col.series[s.i] || col.sec; }

  /** The legend's entries with their figures over the part that is seen. */
  #keys() {
    const col = this.#colours();
    const [from, to] = this.#span();
    const how = this.getAttribute('total') || 'sum';
    const over = (values, a, b) => {
      let sum = 0;
      let n = 0;
      for (let i = a; i <= b; i++) { const v = values[i]; if (typeof v === 'number' && !Number.isNaN(v)) { sum += v; n++; } }
      return how === 'none' || !n ? '' : this.#say(how === 'mean' ? sum / n : sum);
    };
    const keys = this.#data.series.map((s, i) => ({ id: s.id, label: s.label, color: this.#colourOf({ ...s, i }, col), off: this.#hidden.has(s.id), total: over(s.values, from, to) }));
    const c = this.#compare;
    if (c) keys.push({ id: '', label: c.label, color: c.color || col.sec, dash: true, off: false, total: over(c.values, 0, c.values.length - 1) });
    return keys;
  }

  // ---------- changes

  #setRange(r) {
    const n = this.#n();
    let next = null;
    if (Array.isArray(r) && n) {
      const a = Math.max(0, Math.min(n - 1, Math.round(Number(r[0]) || 0)));
      const b = Math.max(a, Math.min(n - 1, Math.round(Number(r[1]) || 0)));
      if (a > 0 || b < n - 1) next = [a, b];
    }
    const was = this.#range;
    if ((was === null && next === null) || (was && next && was[0] === next[0] && was[1] === next[1])) return;
    this.#range = next;
    this.#at = -1;
    this.#paint();
    const [from, to] = this.#span();
    fire(this, 'rangechange', { from, to, all: next === null });
  }

  #toggle(id) {
    if (this.#hidden.has(id)) this.#hidden.delete(id);
    else this.#hidden.add(id);
    this.#paint();
    fire(this, 'serieschange', this.hidden);
  }

  #later() {
    if (this.#frame) return;
    this.#frame = requestAnimationFrame(() => { this.#frame = 0; this.#paint(); });
  }

  // ---------- drawing

  #paint() {
    if (!this.isConnected) return;
    const $ = this.#$;
    const col = this.#colours();
    // Legend.
    const keys = this.hasAttribute('no-legend') ? [] : this.#keys();
    const html = keys.map((k) => (k.id ? `<button class="key" data-id="${esc(k.id)}" aria-pressed="${k.off ? 'false' : 'true'}"><i></i><span class="n">${esc(k.label)}</span>${k.total ? `<b>${esc(k.total)}</b>` : ''}</button>` : `<span class="key still"><i class="dash"></i><span class="n">${esc(k.label)}</span>${k.total ? `<b>${esc(k.total)}</b>` : ''}</span>`)).join('');
    const focused = this.shadowRoot.activeElement?.dataset?.id;
    $.legend.innerHTML = html;
    [...$.legend.children].forEach((el, i) => el.style.setProperty('--c', keys[i].color));
    if (focused) $.legend.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus();
    // Plot.
    const w = $.plot.clientWidth;
    const h = $.plot.clientHeight;
    const ratio = globalThis.devicePixelRatio || 1;
    const [from, to] = this.#span();
    const none = to < from || !this.#shown().some((s) => { for (let i = from; i <= to; i++) if (typeof s.values[i] === 'number') return true; return false; });
    const loading = this.hasAttribute('loading');
    $.note.hidden = !(none || loading);
    $.note.textContent = loading ? 'Reading' : this.getAttribute('empty-text') || 'Nothing to show';
    $.canvas.style.opacity = loading ? '0.35' : '';
    $.canvas.setAttribute('aria-label', `${this.getAttribute('label') || 'Chart'}: ${this.#shown().length} series, ${Math.max(0, to - from + 1)} places`);
    if (w && h) {
      if ($.canvas.width !== Math.round(w * ratio) || $.canvas.height !== Math.round(h * ratio)) { $.canvas.width = Math.round(w * ratio); $.canvas.height = Math.round(h * ratio); }
      const g = $.canvas.getContext('2d');
      g.setTransform(ratio, 0, 0, ratio, 0, 0);
      g.clearRect(0, 0, w, h);
      this.#lay = none ? null : this.#draw(g, w, h, col, this.#at);
    }
    this.#paintTip(col);
    this.#paintZoom(col, ratio);
  }

  /** Draws the plot into a context of w x h and returns where the places lie. */
  #draw(g, w, h, col, at) {
    const [from, to] = this.#span();
    const count = to - from + 1;
    if (count <= 0) return null;
    const shown = this.#shown();
    const bars = this.#bars();
    const stacked = this.#stacked();
    const cmp = this.#compare;
    const value = (s, i) => { const v = s.values[i]; return typeof v === 'number' && !Number.isNaN(v) ? Math.max(0, v) : null; };
    // The scale: the highest figure that is drawn.
    let max = 0;
    for (let i = from; i <= to; i++) {
      if (stacked) max = Math.max(max, this.#sumAt(i, shown) ?? 0);
      else for (const s of shown) max = Math.max(max, value(s, i) ?? 0);
    }
    if (cmp) for (const v of cmp.values) if (typeof v === 'number') max = Math.max(max, v);
    const rowsBelow = cmp && cmp.x.length ? 2 : 1;
    const padT = 16;
    const padB = 8 + rowsBelow * 15;
    const { step, top } = steps(max * (this.hasAttribute('peak') ? 1.06 : 1), Math.max(2, Math.floor((h - padT - padB) / 38)));
    g.font = `11px ${col.font}`;
    let padL = 0;
    // The unit stands once, at the top of the scale.
    const tick = (v) => this.#say(v, v < top - step / 2);
    for (let v = 0; v <= top + step / 2; v += step) padL = Math.max(padL, g.measureText(tick(v)).width);
    padL = Math.ceil(padL) + 10;
    const padR = 10;
    const pw = Math.max(10, w - padL - padR);
    const ph = Math.max(10, h - padT - padB);
    const y = (v) => padT + ph - (v / top) * ph;
    const slot = pw / count;
    const cx = (i) => padL + (i - from + 0.5) * slot;
    // Grid and scale: thin and quiet.
    g.lineWidth = 1;
    g.textBaseline = 'middle';
    g.textAlign = 'right';
    for (let v = 0; v <= top + step / 2; v += step) {
      const yy = Math.round(y(v)) + 0.5;
      g.strokeStyle = col.sep;
      g.beginPath(); g.moveTo(padL, yy); g.lineTo(padL + pw, yy); g.stroke();
      g.fillStyle = col.sec;
      g.fillText(tick(v), padL - 6, yy);
    }
    // Names along the bottom: as many as fit, never over each other.
    const x = this.#data.x;
    const spanMs = this.hasAttribute('time') && typeof x[from] === 'number' ? (x[to] - x[from]) + (count > 1 ? (x[to] - x[from]) / (count - 1) : 0) : 0;
    g.textAlign = 'center';
    g.textBaseline = 'top';
    g.fillStyle = col.sec;
    const sample = this.#name(x[to], spanMs);
    const room = g.measureText(sample).width + 18;
    const every = Math.max(1, Math.ceil(room / slot));
    const marks = this.#roundTimes(from, to, (room / pw) * spanMs);
    if (marks) {
      let last = -Infinity;
      for (const m of marks) {
        const xx = cx(m.i);
        if (xx - last < room || xx - room / 2 < padL - 12 || xx + room / 2 > w + 6) continue;
        g.fillText(m.text, xx, padT + ph + 6);
        last = xx;
      }
    } else for (let i = from; i <= to; i += every) {
      const xx = cx(i);
      if (xx - room / 2 < padL - 12 || xx + room / 2 > w + 6) continue;
      g.fillText(this.#name(x[i], spanMs), xx, padT + ph + 6);
    }
    if (cmp && cmp.x.length) {
      const cn = cmp.values.length;
      const cSpan = this.hasAttribute('time') && typeof cmp.x[0] === 'number' ? cmp.x[cn - 1] - cmp.x[0] : 0;
      const cRoom = g.measureText(this.#name(cmp.x[cn - 1], cSpan)).width + 18;
      const cEvery = Math.max(1, Math.ceil(cRoom / (pw / cn)));
      g.fillStyle = cmp.color || col.sec;
      g.globalAlpha = 0.85;
      for (let i = 0; i < cn; i += cEvery) {
        const xx = padL + ((i + 0.5) / cn) * pw;
        if (xx - cRoom / 2 < padL - 12 || xx + cRoom / 2 > w + 6) continue;
        g.fillText(this.#name(cmp.x[i], cSpan), xx, padT + ph + 21);
      }
      g.globalAlpha = 1;
    }
    // The place under the pointer.
    if (at >= from && at <= to) {
      g.fillStyle = col.text;
      g.globalAlpha = 0.07;
      if (bars) g.fillRect(padL + (at - from) * slot, padT, slot, ph);
      g.globalAlpha = 0.35;
      if (!bars) g.fillRect(Math.round(cx(at)) - 0.5, padT, 1, ph);
      g.globalAlpha = 1;
    }
    g.save();
    g.beginPath(); g.rect(padL, 0, pw, padT + ph); g.clip();
    if (bars) {
      const groups = stacked ? 1 : Math.max(1, shown.length);
      const gap = slot >= 6 ? Math.min(28, slot * 0.2) : slot >= 3 ? 1 : 0;
      const bw = Math.max(slot >= 3 ? 1 : slot, (slot - gap) / groups);
      const round = Math.min(4, bw / 2);
      for (let i = from; i <= to; i++) {
        let base = 0;
        const x0 = padL + (i - from) * slot + gap / 2;
        shown.forEach((s, n) => {
          const v = value(s, i);
          if (v === null || v <= 0) return;
          const yTop = y(stacked ? base + v : v);
          const yBot = y(stacked ? base : 0);
          const left = stacked ? x0 : x0 + n * bw;
          const wide = stacked ? bw : Math.max(1, bw - (bw >= 6 ? 2 : 0));
          // A hair of the background between the parts of a stack keeps them apart.
          const cut = stacked && base > 0 && bw >= 6 && yBot - yTop > 3 ? 1 : 0;
          const last = !stacked || !shown.slice(n + 1).some((o) => (value(o, i) ?? 0) > 0);
          g.fillStyle = this.#colourOf(s, col);
          g.globalAlpha = at === -1 || at === i ? 1 : 0.55;
          g.beginPath();
          if (last && round >= 1.5 && yBot - yTop > round) g.roundRect(left, yTop, wide, yBot - yTop - cut, [round, round, 0, 0]);
          else g.rect(left, yTop, wide, Math.max(0.5, yBot - yTop - cut));
          g.fill();
          if (stacked) base += v;
        });
      }
      g.globalAlpha = 1;
    } else {
      const base = new Array(count).fill(0);
      const paths = shown.map((s) => {
        const pts = [];
        for (let i = from; i <= to; i++) {
          const v = value(s, i);
          if (v === null) { pts.push(null); continue; }
          const low = stacked ? base[i - from] : 0;
          if (stacked) base[i - from] = low + v;
          pts.push([cx(i), y(low + v), y(low)]);
        }
        return { s, pts };
      });
      // Areas of a stack first (from the top one down, so each lies on the ones below), then the lines.
      if (stacked) {
        for (const { s, pts } of [...paths].reverse()) {
          g.fillStyle = this.#colourOf(s, col);
          g.globalAlpha = 0.22;
          let run = [];
          const close = () => {
            if (run.length > 1) { g.beginPath(); run.forEach((p, k) => (k ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]))); for (let k = run.length - 1; k >= 0; k--) g.lineTo(run[k][0], run[k][2]); g.closePath(); g.fill(); }
            run = [];
          };
          for (const p of pts) { if (p) run.push(p); else close(); }
          close();
        }
        g.globalAlpha = 1;
      }
      for (const { s, pts } of paths) {
        g.strokeStyle = g.fillStyle = this.#colourOf(s, col);
        g.lineWidth = 2;
        g.lineJoin = 'round';
        g.beginPath();
        let pen = false;
        pts.forEach((p, k) => {
          if (!p) { pen = false; return; }
          if (pen) g.lineTo(p[0], p[1]); else g.moveTo(p[0], p[1]);
          pen = true;
          // A figure between two gaps would be no line at all: mark it.
          if (!pts[k - 1] && !pts[k + 1]) { g.moveTo(p[0] + 2.5, p[1]); g.arc(p[0], p[1], 2.5, 0, Math.PI * 2); g.moveTo(p[0], p[1]); }
        });
        g.stroke();
        const p = at >= from ? pts[at - from] : null;
        if (p) {
          g.beginPath(); g.arc(p[0], p[1], 4, 0, Math.PI * 2); g.fill();
          g.strokeStyle = col.back; g.lineWidth = 2; g.stroke();
        }
      }
    }
    // The other span: a dashed line over the whole width.
    if (cmp) {
      const cn = cmp.values.length;
      g.strokeStyle = cmp.color || col.sec;
      g.lineWidth = 2;
      g.setLineDash([5, 4]);
      g.beginPath();
      let pen = false;
      for (let i = 0; i < cn; i++) {
        const v = cmp.values[i];
        if (typeof v !== 'number' || Number.isNaN(v)) { pen = false; continue; }
        const xx = padL + ((i + 0.5) / cn) * pw;
        if (pen) g.lineTo(xx, y(Math.max(0, v))); else g.moveTo(xx, y(Math.max(0, v)));
        pen = true;
      }
      g.stroke();
      g.setLineDash([]);
    }
    g.restore();
    // Average and peak of the figure the chart shows as its height.
    if (this.#summed() && (this.hasAttribute('average') || this.hasAttribute('peak'))) {
      let sum = 0;
      let n = 0;
      let best = -1;
      let bestV = -1;
      for (let i = from; i <= to; i++) {
        const v = this.#sumAt(i, shown);
        if (v === null) continue;
        sum += v; n++;
        if (v > bestV) { bestV = v; best = i; }
      }
      if (n && this.hasAttribute('average')) {
        const mean = sum / n;
        const yy = Math.round(y(mean)) + 0.5;
        g.strokeStyle = col.text;
        g.globalAlpha = 0.7;
        g.lineWidth = 1;
        g.setLineDash([4, 4]);
        g.beginPath(); g.moveTo(padL, yy); g.lineTo(padL + pw, yy); g.stroke();
        g.setLineDash([]);
        g.globalAlpha = 1;
        const text = `avg ${this.#say(Math.round(mean * 100) / 100)}`;
        g.font = `600 11px ${col.font}`;
        const tw = g.measureText(text).width + 10;
        g.fillStyle = col.back;
        g.globalAlpha = 0.85;
        g.fillRect(padL + pw - tw, yy - 15, tw, 13);
        g.globalAlpha = 1;
        g.fillStyle = col.text;
        g.textAlign = 'right';
        g.textBaseline = 'bottom';
        g.fillText(text, padL + pw - 4, yy - 2);
      }
      if (best >= 0 && bestV > 0 && this.hasAttribute('peak')) {
        const px = cx(best);
        const py = y(bestV) - 4;
        g.fillStyle = col.text;
        g.beginPath(); g.moveTo(px, py); g.lineTo(px - 4, py - 6); g.lineTo(px + 4, py - 6); g.closePath(); g.fill();
        const text = this.#say(bestV);
        g.font = `600 11px ${col.font}`;
        const tw = g.measureText(text).width;
        const right = px + 8 + tw > padL + pw;
        g.textAlign = right ? 'right' : 'left';
        g.textBaseline = 'middle';
        g.fillText(text, right ? px - 8 : px + 8, py - 3);
      }
    }
    return { from, to, padL, pw, slot, padT, ph, spanMs };
  }

  // ---------- the tooltip and the keyboard

  #placeAt(e) {
    const l = this.#lay;
    if (!l) return -1;
    const r = this.#$.canvas.getBoundingClientRect();
    const i = l.from + Math.floor((e.clientX - r.left - l.padL) / l.slot);
    return i < l.from || i > l.to ? -1 : i;
  }

  #point(i) {
    if (i === this.#at) return;
    this.#at = i;
    this.#paint();
  }

  /** What the tooltip says about a place, also for the picture's reader. */
  #about(i) {
    const col = this.#colours();
    const l = this.#lay;
    const shown = this.#shown();
    const rows = shown.filter((s) => typeof s.values[i] === 'number').map((s) => ({ label: s.label, color: this.#colourOf(s, col), text: this.#say(s.values[i]) }));
    const sum = this.#stacked() && rows.length > 1 ? this.#say(this.#sumAt(i, shown)) : '';
    const c = this.#compare;
    let other = null;
    if (c && l) {
      const k = Math.min(c.values.length - 1, Math.floor(((i - l.from + 0.5) / (l.to - l.from + 1)) * c.values.length));
      if (typeof c.values[k] === 'number') other = { label: c.label, color: c.color || col.sec, text: this.#say(c.values[k]), at: c.x.length ? this.#name(c.x[k], 0, true) : '' };
    }
    return { at: this.#name(this.#data.x[i], 0, true), rows, sum, other };
  }

  #paintTip() {
    const $ = this.#$;
    const l = this.#lay;
    const i = this.#at;
    if (!l || i < l.from || i > l.to) { $.tip.hidden = true; return; }
    const a = this.#about(i);
    const line = (r, dash) => `<div class="ln"><i${dash ? ' class="dash"' : ''}></i><span>${esc(r.label)}</span><b>${esc(r.text)}</b></div>`;
    $.tip.innerHTML = `<div class="at">${esc(a.at)}</div>${a.rows.map((r) => line(r)).join('')}${a.sum ? `<div class="ln sum"><span>Total</span><b>${esc(a.sum)}</b></div>` : ''}${a.other ? `<div class="at sum">${esc(a.other.at)}</div>${line(a.other, true)}` : ''}`;
    const marks = [...$.tip.querySelectorAll('.ln i')];
    const colours = [...a.rows.map((r) => r.color), ...(a.other ? [a.other.color] : [])];
    marks.forEach((el, n) => el.style.setProperty('--c', colours[n]));
    $.tip.hidden = false;
    // Beside the place, on the side that has room.
    const x = l.padL + (i - l.from + 0.5) * l.slot;
    const tw = $.tip.offsetWidth;
    const left = x + 14 + tw > $.plot.clientWidth ? x - 14 - tw : x + 14;
    $.tip.style.transform = `translate(${Math.max(0, Math.round(left))}px, ${l.padT}px)`;
  }

  #key(e) {
    const [from, to] = this.#span();
    if (to < from) return;
    const now = this.#at < from || this.#at > to ? -1 : this.#at;
    const step = e.shiftKey ? 10 : 1;
    const next = { ArrowRight: now < 0 ? from : Math.min(to, now + step), ArrowLeft: now < 0 ? to : Math.max(from, now - step), Home: from, End: to }[e.key];
    if (next !== undefined) {
      e.preventDefault();
      this.#point(next);
      const a = this.#about(next);
      this.#$.said.textContent = `${a.at}: ${a.rows.map((r) => `${r.label} ${r.text}`).join(', ')}${a.sum ? `, total ${a.sum}` : ''}${a.other ? `; ${a.other.label} ${a.other.text}` : ''}`;
    } else if (e.key === 'Escape' && now >= 0) { e.preventDefault(); this.#point(-1); }
    else if ((e.key === 'Enter' || e.key === ' ') && now >= 0) { e.preventDefault(); fire(this, 'pick', { index: now, x: this.#data.x[now] }); }
  }

  // ---------- the slider

  #paintZoom(col, ratio) {
    const $ = this.#$;
    const n = this.#n();
    const on = this.hasAttribute('zoom') && n > 1;
    $.zoom.hidden = !on;
    if (!on) return;
    const w = $.zoom.clientWidth;
    const h = $.zoom.clientHeight;
    if (!w || !h) return;
    if ($.mini.width !== Math.round(w * ratio) || $.mini.height !== Math.round(h * ratio)) { $.mini.width = Math.round(w * ratio); $.mini.height = Math.round(h * ratio); }
    const g = $.mini.getContext('2d');
    g.setTransform(ratio, 0, 0, ratio, 0, 0);
    g.clearRect(0, 0, w, h);
    // All of the data in small: the sum per pixel column.
    const shown = this.#shown();
    const cols = Math.max(1, Math.min(n, Math.floor(w)));
    const sums = new Array(cols).fill(0);
    let max = 0;
    for (let i = 0; i < n; i++) { const c = Math.min(cols - 1, Math.floor((i / n) * cols)); sums[c] = Math.max(sums[c], this.#sumAt(i, shown) ?? 0); max = Math.max(max, sums[c]); }
    g.fillStyle = col.sec;
    g.globalAlpha = 0.55;
    const cw = w / cols;
    if (max > 0) sums.forEach((v, c) => { const hh = (v / max) * (h - 8); g.fillRect(c * cw, h - 4 - hh, Math.max(1, cw - (cw > 3 ? 1 : 0)), hh); });
    g.globalAlpha = 1;
    const [from, to] = this.#span();
    $.win.style.left = `${(from / n) * 100}%`;
    $.win.style.width = `${((to - from + 1) / n) * 100}%`;
    const [a, b] = $.win.querySelectorAll('.grip');
    for (const [el, v] of [[a, from], [b, to]]) {
      el.setAttribute('aria-valuemin', '0');
      el.setAttribute('aria-valuemax', String(n - 1));
      el.setAttribute('aria-valuenow', String(v));
      el.setAttribute('aria-valuetext', this.#name(this.#data.x[v], 0, true));
    }
  }

  #zoomDown(e) {
    if (e.button !== 0) return;
    const n = this.#n();
    const r = this.#$.zoom.getBoundingClientRect();
    const [from, to] = this.#span();
    const grip = e.target.closest('.grip');
    const at = ((e.clientX - r.left) / r.width) * n;
    let kind = grip ? (grip.classList.contains('a') ? 'a' : 'b') : e.target.closest('.win') ? 'move' : 'jump';
    if (kind === 'jump') {
      // A press beside the window brings the window there, then it is dragged.
      const len = to - from + 1;
      const a = Math.max(0, Math.min(n - len, Math.round(at - len / 2)));
      this.#setRange([a, a + len - 1]);
      kind = 'move';
    }
    const [f, t] = this.#span();
    this.#drag = { kind, at, from: f, to: t };
    this.#$.zoom.setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  #zoomMove(e) {
    const d = this.#drag;
    if (!d) return;
    const n = this.#n();
    const r = this.#$.zoom.getBoundingClientRect();
    const by = Math.round(((e.clientX - r.left) / r.width) * n - d.at);
    const len = d.to - d.from;
    if (d.kind === 'move') { const a = Math.max(0, Math.min(n - 1 - len, d.from + by)); this.#setRange([a, a + len]); }
    else if (d.kind === 'a') this.#setRange([Math.max(0, Math.min(d.to, d.from + by)), d.to]);
    else this.#setRange([d.from, Math.max(d.from, Math.min(n - 1, d.to + by))]);
  }

  #zoomUp(e) {
    if (!this.#drag) return;
    this.#drag = null;
    try { this.#$.zoom.releasePointerCapture(e.pointerId); } catch { /* it was not held */ }
  }

  #zoomKey(e) {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    const n = this.#n();
    const [from, to] = this.#span();
    if (e.key === 'Home' || e.key === 'Escape') { e.preventDefault(); return this.reset(); }
    if (!by) return undefined;
    e.preventDefault();
    const step = by * (e.shiftKey ? Math.max(1, Math.round(n / 20)) : 1);
    const grip = e.target.closest('.grip');
    if (!grip) { const a = Math.max(0, Math.min(n - 1 - (to - from), from + step)); return this.#setRange([a, a + (to - from)]); }
    if (grip.classList.contains('a')) return this.#setRange([Math.max(0, Math.min(to, from + step)), to]);
    return this.#setRange([from, Math.max(from, Math.min(n - 1, to + step))]);
  }
}

define('ak-chart', Chart);

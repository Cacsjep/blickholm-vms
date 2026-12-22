// The timeline of the recordings: a thin row for each camera (recorded, and motion on it) and the scale below.
// The time of the clock stays in the middle and the rows move under it: by themselves while it plays, and with
// the pointer when they are dragged. A press brings a point to the middle, the wheel zooms round the middle.
// Up to eight cameras have their names over the left end; more have thinner rows, so they take no more height.
import { fill, h, setText } from '../../../js/dom.js';
import { day, errorText, t, time as timeText } from '../../../js/lang.js';
import { sign } from '../../../js/ui.js';
import { readRows } from './recorded.js';
import { momentText } from './times.js';

const MINUTE = 60_000;
const LEAST = 10 * MINUTE;
const MOST = 7 * 24 * 60 * MINUTE;
const DAY = 1440 * MINUTE;
/** The distances between two marks of the scale. */
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440].map((minutes) => minutes * MINUTE);
/** A mark needs this many pixels for its text. */
const MARK = 76;
const TOP = 5;
/** The height of the scale, and of the time that stands in it. */
const SCALE = 24;
/** A point on its way to the middle takes this long. */
const GLIDE = 220;
/** A pointer that moved less than this pressed and did not drag. */
const PRESS = 3;
const NAMES_FROM = 700;
const FRESH_EVERY = 30_000;
const REST = 120;
const AGAIN = { least: 5000, most: 60_000 };

const COLOURS = ['lane', 'lane-on', 'rec', 'motion', 'tick', 'text', 'sec', 'cursor', 'tip'];

export class Timeline {
  #canvas = h('canvas', { class: 'tl-canvas' });
  #context = this.#canvas.getContext('2d');
  #names = h('div', { class: 'tl-names' });
  #clockText = h('span');
  /** There when the recordings of a camera could not be read; the tooltip says why. */
  #warning = h('span', { class: 'tl-warning', role: 'img', hidden: true }, sign('warn', 'warn'));
  #now;
  #seek;
  #latest;
  #band;
  /** How much time is in sight, and the time at the left edge in the last drawing. */
  #span = 60 * MINUTE;
  #left = 0;
  /** The time in the middle while the rows are dragged. */
  #held = null;
  #glide = null;
  #drag = null;
  #hover = null;
  #rows = [];
  #chosen = null;
  #data = new Map();
  #asked = '';
  #part = null;
  #loading = null;
  #again = null;
  #settle = null;
  #failures = 0;
  #problem = '';
  #repaint = 0;
  #drawn = { at: 0, middle: 0 };
  #fresh = setInterval(() => { if (this.#left + this.#span > Date.now() - 5 * MINUTE) this.#load(true); }, FRESH_EVERY);
  #sizes = new ResizeObserver(() => {
    this.#lay();
    this.#loadSoon();
    this.#paint();
  });
  /** The time in the middle as a button; whoever makes the timeline puts what it opens beside it. */
  button = h('button', { class: 'tl-now', type: 'button', 'aria-haspopup': 'dialog', 'data-tip': t('archive.pick') }, this.#clockText);
  el;

  /** `now()`: the clock. `seek(time, exact)`: the reader goes there. `latest()`: the rows were dragged as far as the present. */
  constructor({ now, seek, latest }) {
    this.#now = now;
    this.#seek = seek;
    this.#latest = latest;
    this.#band = h('div', { class: 'tl-band' }, this.#canvas, this.button, this.#warning);
    this.el = h('div', { class: 'tline' }, this.#names, this.#band);
    this.#listen();
    this.#sizes.observe(this.el);
  }

  /** The cameras `{ id, name }` in the order of their cells. */
  cameras(rows) {
    if (JSON.stringify(rows) === JSON.stringify(this.#rows)) return;
    this.#rows = rows;
    this.#asked = '';
    this.#lay();
    this.#load();
    this.#paint();
  }

  /** The row of the selected cell stands out. */
  choose(id) {
    if (id === this.#chosen) return;
    this.#chosen = id;
    this.#lay();
    this.#paint();
  }

  /** The time in the middle: the clock, or where the rows are dragged to. */
  get middle() {
    if (this.#glide) {
      const share = (performance.now() - this.#glide.since) / GLIDE;
      if (share < 1) return this.#glide.from + (this.#glide.to - this.#glide.from) * (1 - (1 - share) ** 3);
      this.#glide = null;
    }
    return this.#held ?? this.#now();
  }

  /** Runs with every repaint of the page: draws when the clock moved the rows, and now and then for the present and the theme. */
  follow() {
    const { middle } = this;
    const { at, middle: before } = this.#drawn;
    const isMoved = Math.floor(middle / 1000) !== Math.floor(before / 1000) || (Math.abs(middle - before) / this.#span) * this.#canvas.width >= 0.25;
    if (isMoved || performance.now() - at > 250) this.#paint();
  }

  stop() {
    clearInterval(this.#fresh);
    for (const timer of [this.#loading, this.#again, this.#settle]) clearTimeout(timer);
    cancelAnimationFrame(this.#repaint);
    this.#sizes.disconnect();
    this.#rows = [];
  }

  // ---------- where things are

  get #width() { return this.#band.clientWidth || 1; }
  #x(time) { return ((time - this.#left) / this.#span) * this.#width; }
  #time(x) { return this.#left + (x / this.#width) * this.#span; }

  get #shape() {
    const isMany = this.#rows.length > 8;
    const [bar, gap] = isMany ? [4, 2] : [8, 5];
    const pitch = bar + gap;
    return { bar, gap, pitch, isNamed: !isMany && this.#rows.length > 0 && this.el.clientWidth >= NAMES_FROM, below: TOP + Math.max(1, this.#rows.length) * pitch - gap };
  }

  #rowAt(y) {
    const { gap, pitch } = this.#shape;
    return this.#rows[Math.floor((y - TOP + gap / 2) / pitch)];
  }

  #lay() {
    const { below, isNamed, pitch, gap } = this.#shape;
    this.el.style.height = `${below + 4 + SCALE}px`;
    this.#names.hidden = !isNamed;
    this.#names.style.paddingTop = `${TOP - gap / 2}px`;
    this.#names.style.setProperty('--pitch', `${pitch}px`);
    fill(this.#names, isNamed && this.#rows.map(({ id, name }) => h('div', { class: id === this.#chosen ? 'on' : '', title: name }, name)));
  }

  // ---------- what was recorded

  #loadSoon() {
    clearTimeout(this.#loading);
    this.#loading = setTimeout(() => this.#load(), REST);
  }

  async #load(isForced = false) {
    const ids = this.#rows.map(({ id }) => id);
    if (!ids.length) return;
    // What is in sight and more on both sides, in whole widths: dragging a little asks for nothing new.
    const from = Math.floor((this.middle - this.#span / 2 - this.#span) / this.#span) * this.#span;
    const to = from + 4 * this.#span;
    const key = `${ids} ${from} ${to}`;
    if (key === this.#asked && !isForced) return;
    this.#asked = key;
    clearTimeout(this.#again);
    try {
      const data = await readRows(ids, from, to);
      if (this.#asked !== key || !this.#rows.length) return;
      this.#data = data;
      this.#failures = 0;
      this.#problem = '';
    } catch (problem) {
      if (this.#asked !== key || !this.#rows.length) return;
      this.#problem = errorText(problem);
      this.#again = setTimeout(() => this.#load(true), Math.min(AGAIN.most, AGAIN.least * 2 ** this.#failures));
      this.#failures += 1;
    }
    this.#warn();
    this.#paint();
  }

  #warn() {
    const unread = this.#rows.map(({ id }) => this.#data.get(id)?.problem).find(Boolean);
    const text = this.#problem || (unread ? errorText(unread) : '');
    this.#warning.hidden = !text;
    this.#warning.setAttribute('data-tip', text);
    this.#warning.setAttribute('aria-label', text);
  }

  // ---------- drawing

  #paint() {
    this.#repaint ||= requestAnimationFrame(() => this.#draw());
  }

  #draw() {
    this.#repaint = 0;
    const shape = this.#shape;
    const context = this.#context;
    const [width, height] = [this.#width, this.#band.clientHeight];
    const dense = window.devicePixelRatio || 1;
    const [w, ht] = [Math.round(width * dense), Math.round(height * dense)];
    if (this.#canvas.width !== w || this.#canvas.height !== ht) Object.assign(this.#canvas, { width: w, height: ht });
    context.setTransform(dense, 0, 0, dense, 0, 0);
    context.clearRect(0, 0, width, height);
    const style = getComputedStyle(this.el);
    const colour = Object.fromEntries(COLOURS.map((name) => [name, style.getPropertyValue(`--tl-${name}`).trim()]));
    const { middle } = this;
    this.#drawn = { at: performance.now(), middle };
    this.#left = middle - this.#span / 2;
    const part = `${Math.floor(this.#left / this.#span)} ${this.#span}`;
    if (part !== this.#part) this.#loadSoon();
    this.#part = part;

    this.#rows.forEach((row, at) => this.#drawRow(row, TOP + at * shape.pitch, shape, colour));
    context.globalAlpha = 1;
    this.#sayClock(middle);
    context.font = `11px ${style.fontFamily}`;
    context.textBaseline = 'middle';
    this.#drawScale(shape.below + 2, colour);
    if (this.#hover && !this.#drag) this.#drawHover(shape, colour);
    context.fillStyle = colour.cursor;
    context.fillRect(Math.round(width / 2) - 1, 0, 2, height - SCALE + 4);
    if (this.#glide) this.#paint();
  }

  /** The track of a camera as far as the present: what has not happened yet has none. */
  #drawRow({ id }, y, { bar }, colour) {
    const context = this.#context;
    const present = Math.min(this.#width, this.#x(Date.now()));
    if (present <= 0) return;
    const isChosen = id === this.#chosen;
    const row = this.#data.get(id);
    context.save();
    context.globalAlpha = this.#chosen && !isChosen && this.#rows.length > 1 ? 0.5 : 1;
    context.beginPath();
    context.roundRect(0, y, present, bar, bar / 2);
    context.fillStyle = isChosen && this.#rows.length > 1 ? colour['lane-on'] : colour.lane;
    context.fill();
    context.clip();
    this.#drawSpans(row?.recorded, y, bar, colour.rec);
    this.#drawSpans(row?.motion, y, bar, colour.motion);
    context.restore();
  }

  #drawSpans(spans = [], y, bar, colour) {
    const context = this.#context;
    context.fillStyle = colour;
    for (const [from, to] of spans) {
      const start = Math.max(-4, this.#x(from));
      const end = Math.min(this.#width + 4, this.#x(to));
      if (end <= 0 || start >= this.#width) continue;
      const wide = Math.max(1.5, end - start);
      context.beginPath();
      context.roundRect(start, y, wide, bar, Math.min(bar / 2, wide / 2, 3));
      context.fill();
    }
  }

  #sayClock(middle) {
    const text = momentText(middle);
    if (this.#clockText.textContent === text) return;
    setText(this.#clockText, text);
    this.button.setAttribute('aria-label', t('archive.pick.at', { when: text }));
  }

  /** A mark at every step, and the day where it changes. */
  #drawScale(top, colour) {
    const context = this.#context;
    const width = this.#width;
    const step = STEPS.find((one) => (one / this.#span) * width >= MARK) ?? STEPS.at(-1);
    const zoneAt = (time) => new Date(time).getTimezoneOffset() * MINUTE;
    const zone = zoneAt(this.#left);
    const half = this.button.offsetWidth / 2 + 6;
    for (let wall = Math.ceil((this.#left - zone) / step) * step; ; wall += step) {
      // A mark stands at a round time of the clock on the wall, also after summer time began or ended in sight.
      const time = wall + zoneAt(wall + zone);
      if (time >= this.#left + this.#span) break;
      const x = Math.round(this.#x(time)) + 0.5;
      const isMidnight = new Date(time).getHours() === 0 && new Date(time).getMinutes() === 0;
      context.strokeStyle = colour.tick;
      context.beginPath();
      context.moveTo(x, isMidnight ? 0 : top);
      context.lineTo(x, isMidnight ? top + SCALE : top + 5);
      context.stroke();
      const label = isMidnight || step >= DAY ? day(time / 1000) : timeText(time / 1000, { short: true });
      const end = x + 4 + context.measureText(label).width;
      // Under the time in the middle or cut at the edge: the mark stays, its text goes.
      if ((end > width / 2 - half && x + 4 < width / 2 + half) || end > width - 2) continue;
      context.fillStyle = isMidnight ? colour.text : colour.sec;
      context.fillText(label, x + 4, top + 2 + (SCALE - 2) / 2);
    }
  }

  /** A thin line under the pointer, and what the row there is. */
  #drawHover({ pitch, bar, below, isNamed }, colour) {
    const context = this.#context;
    const { x, y } = this.#hover;
    context.fillStyle = colour.sec;
    context.fillRect(Math.round(x), 0, 1, below + 2);
    const row = this.#rowAt(y);
    if (!row) return;
    const time = this.#time(x);
    const data = this.#data.get(row.id);
    const isMotion = data?.motion?.some(([from, to]) => from <= time && time <= to);
    const problem = this.#problem || (data?.problem && errorText(data.problem));
    const text = [!isNamed && row.name, problem || (isMotion && t('view.motion'))].filter(Boolean).join(' · ');
    if (!text) return;
    const wide = Math.min(this.#width - 8, context.measureText(text).width + 12);
    const left = Math.max(4, Math.min(this.#width - wide - 4, x + 10));
    const top = Math.min(below + 4, TOP + this.#rows.indexOf(row) * pitch + bar + 3);
    context.fillStyle = colour.tip;
    context.beginPath();
    context.roundRect(left, top, wide, 18, 5);
    context.fill();
    context.fillStyle = colour.text;
    context.fillText(text, left + 6, top + 9.5, wide - 12);
  }

  // ---------- the pointer

  #listen() {
    const canvas = this.#canvas;
    const place = (e) => {
      const { left, top } = canvas.getBoundingClientRect();
      return { x: e.clientX - left, y: e.clientY - top };
    };
    canvas.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      canvas.setPointerCapture(e.pointerId);
      this.#drag = { x: place(e).x, middle: this.middle, isMoved: false };
      this.#glide = null;
    });
    canvas.addEventListener('pointermove', (e) => {
      this.#hover = place(e);
      this.#move(this.#hover.x);
      this.#paint();
    });
    canvas.addEventListener('pointerup', (e) => this.#release(place(e).x, true));
    canvas.addEventListener('pointercancel', (e) => this.#release(place(e).x, false));
    canvas.addEventListener('pointerleave', () => {
      this.#hover = null;
      this.#paint();
    });
    this.#band.addEventListener('wheel', (e) => this.#wheel(e), { passive: false });
  }

  #move(x) {
    const drag = this.#drag;
    if (!drag || (!drag.isMoved && Math.abs(x - drag.x) <= PRESS)) return;
    drag.isMoved = true;
    this.el.classList.add('panning');
    this.#held = Math.min(Date.now(), drag.middle - ((x - drag.x) / this.#width) * this.#span);
    this.#seek(this.#held, false);
  }

  #release(x, isPressed) {
    const drag = this.#drag;
    this.#drag = null;
    if (!drag) return;
    this.el.classList.remove('panning');
    if (drag.isMoved) {
      const to = this.#held;
      this.#held = null;
      // As far as the present means the newest recordings, not a time without any.
      if (to >= Date.now() - 1500) this.#latest();
      else this.#seek(to, true);
    } else if (isPressed) {
      const to = Math.min(Date.now(), this.#time(x));
      this.#glide = { from: this.middle, to, since: performance.now() };
      this.#seek(to, true);
    }
    this.#paint();
  }

  #wheel(e) {
    e.preventDefault();
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      const to = Math.min(Date.now(), this.middle + ((e.deltaX || e.deltaY) / this.#width) * this.#span);
      this.#glide = null;
      this.#seek(to, false);
      clearTimeout(this.#settle);
      this.#settle = setTimeout(() => this.#seek(this.#now(), true), 250);
    } else if (e.deltaY) {
      this.#span = Math.min(MOST, Math.max(LEAST, this.#span * (e.deltaY > 0 ? 1.25 : 0.8)));
    }
    this.#paint();
  }
}

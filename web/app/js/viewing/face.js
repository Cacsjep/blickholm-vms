// What a cell shows of its camera: the picture, or what there is instead of it. The players say how
// things are (`show`), this draws it.
import { fill, h, setText } from '../../../js/dom.js';
import { count, errorText, t } from '../../../js/lang.js';
import { pill, sign } from '../../../js/ui.js';

/**
 * `show(state)` takes:
 * - `shows`: "pic", "wait" (a ring and `text`), "card" (`icon`, `tone`, `title`, `text`) or "none"
 * - `dim`: with a picture, why it is not of now; the picture is darkened and this stands over it
 * - `note`: with a picture that is not darkened, what is being done
 * - `againAt`: when the next try is, in milliseconds since 1970; counted down below the text
 * - `retry`: a function behind the button "Try again"
 */
export class Face {
  canvas = h('canvas', { class: 'live-pic', width: 16, height: 9 });
  #context = this.canvas.getContext('2d', { alpha: false });
  /** The frames round objects lie over the picture and are as large as it. */
  over = h('canvas', { class: 'live-over', width: 16, height: 9, 'aria-hidden': 'true' });
  #boxes = [];
  #name = h('span', { class: 'live-name', draggable: 'true' });
  #recording = h('i', { class: 'live-rec', 'data-tip': t('view.recording'), role: 'img', 'aria-label': t('view.recording'), hidden: true });
  #motion = h('i', { class: 'live-motion', 'data-tip': t('view.motion'), role: 'img', 'aria-label': t('view.motion'), hidden: true });
  #over = h('span');
  #inside = h('div', { class: 'live-inside', role: 'status' });
  #when = h('span', { class: 'live-when' });
  #state = { shows: 'none' };
  #drawn = '';
  #box = { width: 0, height: 0 };
  #sizes;
  /** The canvas holds a picture. */
  hasPicture = false;
  /** So many times as large the picture is shown (the digital zoom). */
  zoom = 1;
  el = h('div', { class: 'live', 'data-shows': 'none' }, this.canvas, this.over, this.#inside,
    h('div', { class: 'live-veil' }, this.#over), h('div', { class: 'live-marks' }, this.#recording, this.#motion), this.#name);

  /** `resized(width)` gets the width of the picture's place in pixels of the screen. */
  constructor(name, resized = () => {}) {
    this.name(name);
    this.#sizes = new ResizeObserver(([{ contentRect: { width, height } }]) => {
      const dense = window.devicePixelRatio || 1;
      this.#box = { width: width * dense, height: height * dense };
      if (width) resized(Math.round(width * dense));
    });
    this.#sizes.observe(this.el);
  }

  get width() { return Math.round(this.#box.width || this.el.clientWidth * (window.devicePixelRatio || 1)); }

  name(text) {
    setText(this.#name, text);
    this.#name.title = text;
  }

  marks({ recording = false, motion = false } = {}) {
    this.#recording.hidden = !recording;
    this.#motion.hidden = !motion;
  }

  /** Draws a picture with no more pixels than its place has, and closes it unless it is kept. */
  draw(image, { keep = false } = {}) {
    const [width, height] = [image.displayWidth ?? image.width, image.displayHeight ?? image.height];
    const fits = this.#box.width ? Math.min(1, Math.min(this.#box.width / width, this.#box.height / height) * this.zoom) : 1;
    const [w, ht] = [width, height].map((side) => Math.max(2, Math.round(side * fits)));
    if (this.canvas.width !== w || this.canvas.height !== ht) {
      Object.assign(this.canvas, { width: w, height: ht });
      this.el.style.setProperty('--ratio', width / height);
      if (this.#boxes.length) this.#drawBoxes();
    }
    this.#context.drawImage(image, 0, 0, w, ht);
    if (!keep) image.close();
    this.hasPicture = true;
  }

  /** Frames round objects, `{ x, y, width, height }` as shares of the picture. They stay until there are others. */
  boxes(boxes) {
    if (!boxes.length && !this.#boxes.length) return;
    this.#boxes = boxes;
    this.#drawBoxes();
  }

  #drawBoxes() {
    const { width, height } = this.canvas;
    // Another size also empties it.
    Object.assign(this.over, { width, height });
    const context = this.over.getContext('2d');
    const line = Math.max(1, Math.round(window.devicePixelRatio || 1)) * 2;
    const colour = getComputedStyle(this.el).getPropertyValue('--fill').trim();
    // A dark line below the bright one, so it is seen on every picture.
    for (const [style, wide] of [['#000', line * 2], [colour, line]]) {
      Object.assign(context, { strokeStyle: style, lineWidth: wide });
      for (const box of this.#boxes) context.strokeRect(box.x * width, box.y * height, box.width * width, box.height * height);
    }
  }

  forget() {
    this.boxes([]);
    this.hasPicture = false;
  }

  show(state) {
    this.#state = state;
    const { shows, dim = '', note = '', icon = '', tone = '', title = '', text = '', retry } = state;
    const next = JSON.stringify([shows, dim, note, icon, tone, title, text, !!retry, this.hasPicture]);
    if (next !== this.#drawn) {
      this.#drawn = next;
      this.el.dataset.shows = shows;
      this.el.toggleAttribute('data-behind', shows === 'card' && this.hasPicture);
      this.el.toggleAttribute('data-dim', !!dim);
      setText(this.#over, dim || note);
      this.#over.hidden = shows !== 'pic' || !(dim || note);
      this.#fill(state);
    }
    this.#count();
  }

  #fill({ shows, icon, tone = '', title, text, retry }) {
    if (shows === 'wait') fill(this.#inside, h('ak-spinner', { label: text }), this.#when);
    else if (shows === 'card') {
      fill(this.#inside, h('span', { class: `live-icon ${tone}` }, sign(icon)), h('strong', {}, title), text && h('p', { 'data-tip': text }, text), this.#when,
        retry && pill(t('action.again'), () => this.#state.retry?.(), { kind: 'tiny' }));
    } else fill(this.#inside);
  }

  #count() {
    const { againAt } = this.#state;
    const left = againAt ? Math.ceil((againAt - Date.now()) / 1000) : 0;
    setText(this.#when, left > 0 ? count('view.again_in', left) : '');
  }

  stop() {
    this.#sizes.disconnect();
  }
}

/** The state of a cell whose connection is away. `down`: see `Connection`. */
export function awayState(face, { problem, againAt }, tried, retry) {
  if (problem) return problemState(problem, { againAt, retry });
  if (!tried) return { shows: 'wait', text: t('view.step.connect') };
  if (face.hasPicture) return { shows: 'pic', dim: t('view.reconnecting') };
  return { shows: 'wait', text: t('view.reconnecting'), againAt };
}

const NOT_ALLOWED = ['action.not_allowed', 'media.not_visible'];

/** The card of an error `{ code, values, error }`: what is wrong, why and what to do. */
export function problemState(problem, { againAt = null, retry } = {}) {
  if (NOT_ALLOWED.includes(problem.code)) return { shows: 'card', icon: 'eyeoff', title: t('view.not_allowed'), text: errorText(problem) };
  return { shows: 'card', icon: 'warn', tone: 'bad', title: t('view.no_picture'), text: errorText(problem), againAt, retry };
}

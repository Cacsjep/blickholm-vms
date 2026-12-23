// The digital zoom of a cell: the picture that is there is shown larger, in the browser alone. The wheel zooms
// towards the pointer, a drag moves the picture while it is zoomed, two fingers do both, and a drag over the whole
// picture draws a rectangle to zoom to. Kept are the scale and the point of the picture in the middle of the cell, so
// the same part stays in sight when the cell or the picture has another size.
import { h, setText } from '../../../js/dom.js';
import { number, t } from '../../../js/lang.js';
import { sign } from '../../../js/ui.js';

const MOST = 8;
/** A pointer may wander this far before a press is a drag. */
const PRESS = 4;
/** What lies over the picture and has a press for itself. The wheel goes through it. */
const OURS = 'button, [draggable], .live-inside > *';

const far = (a, b) => Math.hypot(a.x - b.x, a.y - b.y);
const between = (a, b) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });

export class Zoom {
  #box;
  #canvas;
  #over;
  #changed;
  #scale = 1;
  #middle = { x: 0.5, y: 0.5 };
  /** The pointers that are down, `{ x, y, from }` by their id. */
  #points = new Map();
  #isPanning = false;
  /** The rectangle that is being drawn: `{ id, from, to }`. */
  #framing = null;
  #frame = h('div', { class: 'vw-frame', hidden: true, 'aria-hidden': 'true' });
  #times = h('span');
  #badge = h('button', { class: 'vw-zoom', type: 'button', hidden: true, 'data-tip': t('view.zoom.whole'), onclick: () => { this.reset(); this.#box.focus({ preventScroll: true }); } }, sign('zoomout'), this.#times);
  #sizes = new ResizeObserver(() => this.#apply());
  #pixels = new MutationObserver(() => this.#apply());

  /** `box`: the cell. `over`: what lies over the picture and goes with it. `changed(scale)` runs when the scale is another one. */
  constructor({ box, canvas, over, changed }) {
    this.#over = over;
    this.#box = box;
    this.#canvas = canvas;
    this.#changed = changed;
    box.append(this.#badge, this.#frame);
    this.#listen();
    this.#sizes.observe(canvas);
    this.#pixels.observe(canvas, { attributes: true, attributeFilter: ['width', 'height'] });
  }

  get isZoomed() { return this.#scale > 1; }

  reset() { this.#set(1); }

  stop() {
    this.#sizes.disconnect();
    this.#pixels.disconnect();
  }

  /** The size of the cell and of the whole picture in it, which keeps its shape. */
  #lie() {
    const { clientWidth: w, clientHeight: ht, width, height } = this.#canvas;
    const fits = Math.min(w / width, ht / height);
    return { w, h: ht, pw: width * fits, ph: height * fits };
  }

  /** The middle nearest to the wanted one that leaves no edge of the picture inside the cell. */
  #kept(middle, room, size) {
    const half = room / (2 * this.#scale * size);
    return half >= 0.5 ? 0.5 : Math.min(1 - half, Math.max(half, middle));
  }

  #apply() {
    if (!this.isZoomed) {
      this.#place('');
      return;
    }
    const { w, h: ht, pw, ph } = this.#lie();
    if (!pw || !ph) return;
    this.#middle = { x: this.#kept(this.#middle.x, w, pw), y: this.#kept(this.#middle.y, ht, ph) };
    const [x, y] = [(0.5 - this.#middle.x) * pw * this.#scale, (0.5 - this.#middle.y) * ph * this.#scale];
    this.#place(`translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) scale(${this.#scale.toFixed(4)})`);
  }

  #place(transform) {
    for (const { style } of [this.#canvas, this.#over]) style.transform = transform;
  }

  #set(scale, middle = this.#middle) {
    const before = this.#scale;
    this.#scale = scale < 1.02 ? 1 : Math.min(MOST, scale);
    this.#middle = this.isZoomed ? middle : { x: 0.5, y: 0.5 };
    this.#apply();
    if (this.#scale === before) return;
    this.#box.classList.toggle('zoomed', this.isZoomed);
    this.#badge.hidden = !this.isZoomed;
    setText(this.#times, `${number(Math.round(this.#scale * 10) / 10)}×`);
    this.#badge.setAttribute('aria-label', t('view.zoom.whole'));
    this.#changed(this.#scale);
  }

  /** Scales so that the point of the picture under `{ x, y }` of the window stays there. */
  #at({ x, y }, by) {
    const { w, h: ht, pw, ph } = this.#lie();
    if (!pw || !ph) return;
    // The canvas fills its parent; its own rectangle is the scaled one.
    const { left, top } = this.#canvas.parentElement.getBoundingClientRect();
    const next = Math.min(MOST, Math.max(1, this.#scale * by));
    const move = 1 / this.#scale - 1 / next;
    this.#set(next, { x: this.#middle.x + ((x - left - w / 2) / pw) * move, y: this.#middle.y + ((y - top - ht / 2) / ph) * move });
  }

  #pan(dx, dy) {
    const { pw, ph } = this.#lie();
    if (!this.isZoomed || !pw || !ph) return;
    this.#middle = { x: this.#middle.x - dx / (pw * this.#scale), y: this.#middle.y - dy / (ph * this.#scale) };
    this.#apply();
  }

  /** From the whole picture: the rectangle between two points of the window fills the cell. */
  #to(from, to) {
    const { w, h: ht, pw, ph } = this.#lie();
    if (!pw || !ph) return;
    const box = this.#canvas.parentElement.getBoundingClientRect();
    const middle = between(from, to);
    this.#set(Math.min(w / Math.abs(to.x - from.x), ht / Math.abs(to.y - from.y)),
      { x: (middle.x - box.left - (w - pw) / 2) / pw, y: (middle.y - box.top - (ht - ph) / 2) / ph });
  }

  // ---------- the pointer

  get #hasPicture() { return this.#canvas.parentElement.dataset.shows === 'pic'; }

  #listen() {
    const box = this.#box;
    box.addEventListener('wheel', (e) => this.#wheel(e), { passive: false });
    box.addEventListener('pointerdown', (e) => this.#press(e));
    box.addEventListener('pointermove', (e) => {
      if (this.#framing?.id === e.pointerId) this.#draw(e);
      else this.#move(e);
    });
    box.addEventListener('pointerup', (e) => this.#release(e, true));
    box.addEventListener('pointercancel', (e) => this.#release(e, false));
    // A finger is held by what it touched first, until the cell takes it over.
    box.addEventListener('lostpointercapture', (e) => { if (e.target === box) this.#release(e, false); });
  }

  #wheel(e) {
    if (!e.deltaY || !this.#hasPicture) return;
    e.preventDefault(); // also with Ctrl, which is how a touchpad says that two fingers pinch
    const pixels = e.deltaY * ([1, 33, 100][e.deltaMode] ?? 1);
    const way = e.ctrlKey && Math.abs(pixels) < 50 ? 0.01 : 0.002;
    this.#at({ x: e.clientX, y: e.clientY }, Math.exp(-Math.min(240, Math.max(-240, pixels)) * way));
  }

  #press(e) {
    const isTouch = e.pointerType === 'touch';
    if (e.target.closest(OURS) || (!isTouch && e.button !== 0) || this.#points.size > 1) return;
    const from = { x: e.clientX, y: e.clientY };
    if (!this.isZoomed && !isTouch && !this.#points.size) {
      if (this.#hasPicture) this.#framing = { id: e.pointerId, from, to: from };
      return;
    }
    this.#points.set(e.pointerId, { ...from, from });
  }

  #hold(id) {
    try {
      this.#box.setPointerCapture(id);
    } catch {
      // The pointer is gone already.
    }
  }

  #draw(e) {
    const framing = this.#framing;
    if (!e.buttons) {
      this.#endFrame(false);
      return;
    }
    framing.to = { x: e.clientX, y: e.clientY };
    if (this.#frame.hidden) {
      if (far(framing.from, framing.to) < PRESS) return;
      this.#box.classList.add('framing');
      this.#hold(e.pointerId);
      this.#frame.hidden = false;
    }
    const { from, to } = framing;
    const box = this.#box.getBoundingClientRect();
    Object.assign(this.#frame.style, {
      left: `${Math.min(from.x, to.x) - box.left}px`,
      top: `${Math.min(from.y, to.y) - box.top}px`,
      width: `${Math.abs(to.x - from.x)}px`,
      height: `${Math.abs(to.y - from.y)}px`,
    });
  }

  #endFrame(isWanted) {
    const { from, to } = this.#framing;
    this.#framing = null;
    this.#frame.hidden = true;
    this.#box.classList.remove('framing');
    if (isWanted && Math.abs(to.x - from.x) >= PRESS && Math.abs(to.y - from.y) >= PRESS) this.#to(from, to);
  }

  #move(e) {
    const point = this.#points.get(e.pointerId);
    if (!point) return;
    if (!e.buttons) {
      this.#release(e, false); // let go outside the cell
      return;
    }
    const now = { x: e.clientX, y: e.clientY };
    if (!this.#isPanning) {
      if (this.#points.size === 1 && (!this.isZoomed || far(now, point.from) < PRESS)) return;
      this.#isPanning = true;
      this.#box.classList.add('panning');
      for (const id of this.#points.keys()) this.#hold(id);
    }
    const before = [...this.#points.values()].map(({ x, y }) => ({ x, y }));
    const [dx, dy] = [now.x - point.x, now.y - point.y];
    Object.assign(point, now);
    if (before.length === 1) {
      this.#pan(dx, dy);
      return;
    }
    const after = [...this.#points.values()];
    const [was, is] = [between(...before), between(...after)];
    this.#pan(is.x - was.x, is.y - was.y);
    if (far(...before) > 10) this.#at(is, far(...after) / far(...before));
  }

  #release(e, isWanted) {
    if (this.#framing?.id === e.pointerId) this.#endFrame(isWanted);
    if (!this.#points.delete(e.pointerId) || this.#points.size) return;
    this.#isPanning = false;
    this.#box.classList.remove('panning');
  }
}

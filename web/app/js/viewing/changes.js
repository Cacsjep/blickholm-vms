// Where a picture is another than the one before it: both are made small, compared cell by cell, and the cells that
// differ enough light up over the picture and fade. This is the browser's own look at the picture, for
// where the recording server gives no cells (motion-cells.js). Whether there is motion the server decides.
import { h } from '../../../js/dom.js';

/** So many cells along the longer side of a picture. */
const CELLS = 64;
/** The least time between two comparisons, and how long a cell fades, in milliseconds. */
const EVERY = 1000 / 15;
const FADE = 500;
/** After so long the picture before is no longer one to compare with. */
const LONG = 10_000;
/** How much a lit cell covers of the picture. */
const STRONG = 0.55;
/** What a camera begins with, as on the recording server. */
const USUAL = 50;

/** How much the brightness of a cell (0 to 255) has to change. At 100 a little more than noise is enough; the steps are finer there. */
const leastOf = (sensitivity) => 1.5 + 60 * ((100 - sensitivity) / 100) ** 2;

export class Changes {
  /** Lies over the picture, one pixel a cell. */
  el = h('canvas', { class: 'live-changes', width: 16, height: 9 });
  #isOn = false;
  #least = leastOf(USUAL);
  #small = null;
  #size = '';
  /** The brightness of the cells in the picture before. */
  #before = null;
  /** How bright each cell is lit, from 0 to 1. */
  #levels = null;
  #seenAt = 0;
  #paintedAt = 0;
  #colour = '';
  #frame = 0;

  get isOn() { return this.#isOn; }

  set(on) {
    this.#isOn = on;
    this.forget();
  }

  /** From 1 to 100, as it is set for the camera: the higher, the smaller a change that lights up. */
  set sensitivity(number) { this.#least = leastOf(number); }

  /** What comes next does not follow what was there. */
  forget() {
    cancelAnimationFrame(this.#frame);
    this.#frame = 0;
    this.#before = null;
    if (!this.#levels) return;
    this.#levels.fill(0);
    this.el.getContext('2d').clearRect(0, 0, this.el.width, this.el.height);
  }

  /** `picture`: the canvas with the picture that is shown now. */
  see(picture) {
    if (!this.#isOn || document.hidden) return;
    const now = performance.now();
    const since = now - this.#seenAt;
    if (since < EVERY) return;
    this.#seenAt = now;
    const size = `${picture.width}x${picture.height}`;
    if (size !== this.#size) this.#lay(picture, size);
    else if (since > LONG) this.forget();
    const before = this.#before;
    this.#before = this.#read(picture);
    if (!before) return;
    let isAny = false;
    this.#before.forEach((value, at) => {
      if (Math.abs(value - before[at]) < this.#least) return;
      this.#levels[at] = 1;
      isAny = true;
    });
    if (!isAny || this.#frame) return;
    this.#colour = getComputedStyle(this.el).getPropertyValue('--fill').trim();
    this.#paintedAt = now;
    this.#frame = requestAnimationFrame(this.#paint);
  }

  /** The cells of a picture of another size. */
  #lay({ width, height }, size) {
    this.forget();
    this.#size = size;
    const [w, ht] = [width, height].map((side) => Math.max(1, Math.round((side * CELLS) / Math.max(width, height))));
    this.#small ??= h('canvas').getContext('2d', { alpha: false, willReadFrequently: true });
    Object.assign(this.#small.canvas, { width: w, height: ht });
    this.#small.imageSmoothingQuality = 'medium'; // every pixel counts for its cell, not one of many
    Object.assign(this.el, { width: w, height: ht });
    this.#levels = new Float32Array(w * ht);
  }

  #read(picture) {
    const { width, height } = this.el;
    this.#small.drawImage(picture, 0, 0, width, height);
    const { data } = this.#small.getImageData(0, 0, width, height);
    return Float32Array.from(this.#levels, (_, at) => 0.2126 * data[at * 4] + 0.7152 * data[at * 4 + 1] + 0.0722 * data[at * 4 + 2]);
  }

  /** Runs only while a cell is lit. */
  #paint = (now) => {
    const faded = Math.max(0, now - this.#paintedAt) / FADE;
    this.#paintedAt = Math.max(now, this.#paintedAt);
    const { width, height } = this.el;
    const context = this.el.getContext('2d');
    const cells = context.createImageData(width, height);
    let isLit = false;
    this.#levels.forEach((level, at) => {
      if (!level) return;
      const left = Math.max(0, level - faded);
      this.#levels[at] = left;
      cells.data[at * 4 + 3] = left * STRONG * 255;
      isLit ||= left > 0;
    });
    context.putImageData(cells, 0, 0);
    // The cells take the colour, and keep how much they cover.
    Object.assign(context, { globalCompositeOperation: 'source-in', fillStyle: this.#colour });
    context.fillRect(0, 0, width, height);
    this.#frame = isLit ? requestAnimationFrame(this.#paint) : 0;
  };
}

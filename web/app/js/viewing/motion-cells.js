// The cells in which the recording server saw a change, over the live picture: 64 x 36 for every picture, whatever its shape.
import { h } from '../../../js/dom.js';

const ACROSS = 64;
const DOWN = 36;
/** How much a cell covers of the picture. */
const STRONG = 0.5;

export class MotionCells {
  el = h('canvas', { width: ACROSS, height: DOWN });
  #isEmpty = true;

  /**
   * `cells`: a bit for each, row by row, the lowest of a byte first, as base64. `picture`: the canvas they lie on, whose
   * size they take, so that both are fitted into their place alike.
   */
  draw(cells, picture) {
    const bits = Uint8Array.from(atob(cells), (letter) => letter.charCodeAt(0));
    const { width, height } = picture;
    // Another size also empties it.
    if (this.el.width !== width || this.el.height !== height) Object.assign(this.el, { width, height });
    else this.clear();
    const context = this.el.getContext('2d');
    Object.assign(context, { globalAlpha: STRONG, fillStyle: getComputedStyle(this.el).getPropertyValue('--fill').trim() });
    const edge = (at, of, size) => Math.round((at * size) / of);
    for (let at = 0; at < ACROSS * DOWN; at += 1) {
      if (!((bits[at >> 3] >> (at % 8)) & 1)) continue;
      const [x, y] = [at % ACROSS, Math.floor(at / ACROSS)];
      const [left, top] = [edge(x, ACROSS, width), edge(y, DOWN, height)];
      context.fillRect(left, top, edge(x + 1, ACROSS, width) - left, edge(y + 1, DOWN, height) - top);
      this.#isEmpty = false;
    }
  }

  clear() {
    if (this.#isEmpty) return;
    this.#isEmpty = true;
    this.el.getContext('2d').clearRect(0, 0, this.el.width, this.el.height);
  }
}

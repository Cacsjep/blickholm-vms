// What the viewing area shows: the layout, the camera of each cell, live or archive and its time. It outlives the
// view, so whoever comes back finds it as it was; the browser keeps layout and cameras for each user.
import { LAYOUTS, larger, sizeOf } from './layouts.js';

const MODES = ['live', 'archive'];

export class Shown {
  layout = '2x2';
  /** The id of the camera in each cell, or null. Those beyond the layout come back with a larger one. */
  cells = [];
  mode = 'live';
  /** Where the archive stands, in milliseconds since 1970; null for the newest recordings. */
  time = null;
  #store;

  /** `start`: what a scene begins with; then nothing is kept. */
  constructor(user, start) {
    this.#store = start ? null : `bh.viewing.${user.id}`;
    this.#take(start ?? kept(this.#store));
  }

  #take({ layout, cells, mode, time } = {}) {
    if (Object.hasOwn(LAYOUTS, layout)) this.layout = layout;
    if (Array.isArray(cells)) this.cells = cells.map((id) => (typeof id === 'string' ? id : null));
    if (MODES.includes(mode)) this.mode = mode;
    if (Number.isFinite(time)) this.time = time;
  }

  /** The cells of the layout. */
  get inSight() {
    return Array.from({ length: sizeOf(this.layout) }, (_, at) => this.cells[at] ?? null);
  }

  setLayout(layout) {
    this.layout = layout;
    this.#keep();
  }

  /**
   * Puts cameras in, the first into the cell `at`, the others into the free ones; without `at` all go into
   * free ones, for which the grid grows. A camera is shown once, so one that is there already moves.
   * Gives the cell of the first.
   */
  put(ids, at = null) {
    const [first, ...others] = ids;
    const cells = this.inSight.concat(this.cells.slice(sizeOf(this.layout)));
    const isThere = this.inSight.indexOf(first);
    if (at === null && isThere >= 0 && !others.length) return isThere;
    if (at !== null) {
      const from = cells.indexOf(first);
      if (from >= 0) cells[from] = cells[at];
      cells[at] = first;
    }
    for (const id of at === null ? ids : others) {
      if (this.#visible(cells).includes(id)) continue;
      cells.forEach((one, place) => { if (one === id) cells[place] = null; });
      let free = this.#visible(cells).indexOf(null);
      if (free < 0 && larger(this.layout)) {
        free = sizeOf(this.layout);
        this.layout = larger(this.layout);
        // What was beyond the old layout gives way: nobody asked for it now.
        cells.length = free;
        while (cells.length < sizeOf(this.layout)) cells.push(null);
      }
      cells[free < 0 ? sizeOf(this.layout) - 1 : free] = id;
    }
    this.cells = cells;
    this.#keep();
    return this.inSight.indexOf(first);
  }

  #visible(cells) { return cells.slice(0, sizeOf(this.layout)); }

  remove(at) {
    this.cells = this.inSight.concat(this.cells.slice(sizeOf(this.layout)));
    this.cells[at] = null;
    this.#keep();
  }

  #keep() {
    if (!this.#store) return;
    try {
      localStorage.setItem(this.#store, JSON.stringify({ layout: this.layout, cells: this.cells }));
    } catch {
      // The browser keeps nothing: it is as long as the page is open.
    }
  }
}

function kept(store) {
  try {
    return JSON.parse(localStorage.getItem(store)) ?? {};
  } catch {
    return {};
  }
}

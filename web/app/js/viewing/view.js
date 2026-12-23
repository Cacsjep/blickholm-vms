// The viewing area: a grid of cameras, live or with their recordings on one clock.
import '../../../kit/elements/choice.js';
import '../../../kit/elements/select.js';
import { h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { say } from '../../../js/ui.js';
import { CARRIED, camerasOf } from './cameras.js';
import { Cell } from './cell.js';
import { Connections } from './connection.js';
import { Controls } from './controls.js';
import { LAYOUTS } from './layouts.js';
import { Session } from './session.js';

const LOOK_EVERY = 1000;
/** The arrow keys and Space mean something else in there. */
const TYPING = 'input, textarea, [contenteditable], .tree-column, ak-menu, ak-date, ak-seg, dialog, .user-panel';

export class ViewingArea {
  full = true;
  #app;
  #shown;
  #connections = new Connections();
  #cameras = [];
  /** The system has more cameras than the list. */
  #isListCut = false;
  /** The cells with a camera, by its id. */
  #cells = new Map();
  /** What stands in each place of the layout: a cell with a camera or an empty one. */
  #places = [];
  #selected = 0;
  #big = null;
  #session = null;
  #controls = null;
  #isBuilt = false;
  #grid = h('div', { class: 'vw-grid' });
  #empty = h('ak-empty', { heading: t('view.empty'), text: t('view.empty.how') });
  #mode = h('ak-seg', { label: t('view.mode') }, ['live', 'archive'].map((mode) => h('option', { value: mode }, t(`view.${mode}`))));
  #layout = h('ak-menu', { class: 'small', label: t('view.layout'), icon: 'down', align: 'end' });
  #timer = setInterval(() => this.#paint(), LOOK_EVERY);
  /** In the notch at the foot. */
  actions = h('div', { class: 'vw-switch' }, this.#mode, this.#layout);
  el = h('div', { class: 'vw' }, h('div', { class: 'vw-room' }, this.#grid, this.#empty));

  constructor(app) {
    this.#app = app;
    this.#shown = app.viewing;
    this.#mode.setAttribute('value', this.#shown.mode);
    this.#mode.addEventListener('change', (e) => this.#setMode(e.detail));
    this.#layout.addEventListener('select', (e) => this.#setLayout(e.detail));
    this.#grid.addEventListener('focusin', (e) => this.#select(this.#at(e)));
    this.#grid.addEventListener('pointerdown', (e) => this.#select(this.#at(e)));
    this.#grid.addEventListener('dblclick', (e) => { if (!e.target.closest('button')) this.#enlarge(this.#at(e)); });
    for (const what of ['dragstart', 'dragover', 'dragleave', 'drop']) this.#grid.addEventListener(what, (e) => this.#drag(e));
    addEventListener('keydown', this.#key);
    document.addEventListener('visibilitychange', this.#hide);
  }

  /** The first one comes when the area is in the page, so the cells know their size. */
  update(state) {
    this.#cameras = camerasOf(state);
    this.#isListCut = state.system?.cameras_more === true;
    if (this.#isBuilt) {
      for (const [id, cell] of this.#cells) cell.update(this.#camera(id), this.#isListCut);
      this.#controls?.rows(this.#chosenId);
      return;
    }
    this.#arrange();
    this.#isBuilt = true;
    this.#setMode(this.#shown.mode);
  }

  /** Shows cameras, by their ids: the first in the cell `at`, or all in free ones. */
  put(ids, at = null) {
    this.#big = null;
    const to = this.#shown.put(ids, at);
    this.#arrange();
    this.#select(to);
  }

  stop() {
    clearInterval(this.#timer);
    removeEventListener('keydown', this.#key);
    document.removeEventListener('visibilitychange', this.#hide);
    this.#endArchive();
    for (const cell of this.#cells.values()) cell.stop();
    this.#connections.stop();
  }

  #camera(id) { return this.#cameras.find((camera) => camera.id === id) ?? null; }
  get #chosenId() { return this.#shown.inSight[this.#selected] ?? null; }
  get #chosen() { return this.#cells.get(this.#chosenId) ?? null; }

  // ---------- the grid

  #arrange() {
    const { side, cells: places } = LAYOUTS[this.#shown.layout];
    const ids = this.#shown.inSight;
    for (const [id, cell] of this.#cells) {
      if (ids.includes(id)) continue;
      cell.stop();
      this.#cells.delete(id);
    }
    for (const place of this.#places) if (place.classList.contains('empty')) place.remove();
    this.#grid.style.gridTemplate = `repeat(${side}, minmax(0, 1fr)) / repeat(${side}, minmax(0, 1fr))`;
    const fresh = [];
    this.#places = ids.map((id, at) => {
      let cell = id && this.#cells.get(id);
      if (id && !cell) {
        cell = this.#make(id);
        this.#cells.set(id, cell);
        fresh.push(cell);
      }
      const el = cell ? cell.el : h('div', { class: 'vw-cell empty', tabindex: 0, role: 'group', 'aria-label': t('view.cell.empty', { n: at + 1 }) });
      const { x, y, size } = places[at];
      el.style.gridArea = `${y + 1} / ${x + 1} / span ${size} / span ${size}`;
      return el;
    });
    // Only what is not in its place already is moved: a moved element loses the focus.
    this.#places.forEach((el, at) => { if (this.#grid.children[at] !== el) this.#grid.insertBefore(el, this.#grid.children[at] ?? null); });
    for (const cell of fresh) {
      cell.update(this.#camera(cell.camera.id), this.#isListCut);
      // At the beginning all start together, with the mode.
      if (this.#isBuilt) cell.start(this.#session);
    }
    this.#empty.hidden = ids.some(Boolean);
    this.#selected = Math.min(this.#selected, ids.length - 1);
    this.#layout.setAttribute('text', t(`view.layout.${this.#shown.layout}`));
    this.#layout.options = Object.keys(LAYOUTS).map((value) => ({ value, label: t(`view.layout.${value}`), icon: value === this.#shown.layout ? 'check' : '' }));
    this.#mark();
  }

  #make(id) {
    const camera = this.#camera(id) ?? { id, name: t('view.gone.name'), server: null };
    const place = () => this.#shown.inSight.indexOf(id);
    return new Cell({ camera, connections: this.#connections, enlarge: () => this.#enlarge(place()), remove: () => this.#remove(place()), sounds: () => this.#mute() });
  }

  /** Only one camera is heard at a time. */
  #mute() {
    for (const cell of this.#cells.values()) cell.mute();
  }

  #setLayout(layout) {
    this.#big = null;
    this.#shown.setLayout(layout);
    this.#arrange();
  }

  #remove(at) {
    this.#big = null;
    this.#shown.remove(at);
    this.#arrange();
    this.#places[at]?.focus({ preventScroll: true });
  }

  #at(e) { return this.#places.indexOf(e.target.closest('.vw-cell')); }

  #select(at) {
    if (at < 0 || at === this.#selected) return;
    this.#selected = at;
    this.#mark();
  }

  /** One cell over the whole grid, or all of them again. */
  #enlarge(at) {
    if (at < 0 || !this.#shown.inSight[at]) return;
    this.#big = this.#big === null ? at : null;
    this.#mark();
  }

  #mark() {
    const ids = this.#shown.inSight;
    this.#grid.classList.toggle('one', this.#big !== null);
    this.#places.forEach((el, at) => el.classList.toggle('selected', at === this.#selected));
    for (const [id, cell] of this.#cells) {
      const isBig = this.#big !== null && ids[this.#big] === id;
      cell.large(isBig);
      cell.pause(document.hidden || (this.#big !== null && !isBig));
    }
    this.#controls?.rows(this.#chosenId);
  }

  #paint() {
    for (const cell of this.#cells.values()) cell.paint();
  }

  // ---------- live and archive

  #setMode(mode) {
    this.#endArchive();
    this.#shown.mode = mode;
    this.el.dataset.mode = mode;
    this.#mode.setAttribute('value', mode);
    if (mode === 'archive') this.#startArchive();
    for (const cell of this.#cells.values()) cell.start(this.#session);
  }

  #startArchive() {
    this.#session = new Session({
      time: this.#shown.time ?? Date.now(),
      changed: () => this.#controls?.changed(),
      painted: () => this.#controls?.follow(),
      tooSlow: () => say(t('archive.too_slow'), 'warn'),
    });
    this.#controls = new Controls({
      session: this.#session,
      cameras: () => this.#shown.inSight.map((id) => id && this.#camera(id)).filter((camera) => camera?.server).map(({ id, name }) => ({ id, name })),
      player: () => this.#chosen?.player ?? [...this.#cells.values()].find((cell) => cell.player)?.player ?? null,
    });
    this.el.append(this.#controls.el);
    this.#controls.rows(this.#chosenId);
  }

  #endArchive() {
    if (!this.#session) return;
    this.#shown.time = this.#session.now();
    this.#controls.stop();
    this.#controls.el.remove();
    this.#session.stop();
    this.#session = null;
    this.#controls = null;
  }

  /** A page nobody sees gets no video, and its clock stands. */
  #hide = () => {
    if (document.hidden) this.#session?.pause();
    this.#mark();
  };

  // ---------- the mouse and the keyboard

  #drag(e) {
    const at = this.#at(e);
    const id = this.#shown.inSight[at];
    if (e.type === 'dragstart') {
      if (!id) return;
      e.dataTransfer.setData(CARRIED, JSON.stringify([id]));
      e.dataTransfer.effectAllowed = 'copyMove';
      return;
    }
    if (!e.dataTransfer.types.includes(CARRIED)) return;
    const isOver = e.type === 'dragover' && at >= 0;
    this.#places.forEach((el, place) => el.classList.toggle('drop', isOver && place === at));
    if (isOver) e.preventDefault();
    if (e.type !== 'drop' || at < 0) return;
    e.preventDefault();
    const ids = carried(e.dataTransfer.getData(CARRIED)).filter((one) => this.#camera(one));
    if (ids.length) this.put(ids, at);
  }

  #key = (e) => {
    if (e.defaultPrevented || e.altKey || e.metaKey || document.querySelector('dialog[open]') || e.target.closest?.(TYPING)) return;
    const work = this.#keys(e);
    if (!work) return;
    // A button that has the focus is pressed with these keys.
    if ((e.key === ' ' || e.key === 'Enter') && e.target.closest?.('button')) return;
    e.preventDefault();
    work();
  };

  #keys({ key, ctrlKey, shiftKey }) {
    const always = {
      l: () => this.#setMode(this.#shown.mode === 'live' ? 'archive' : 'live'),
      Enter: () => this.#enlarge(this.#selected),
      Delete: () => { if (this.#chosenId) this.#remove(this.#selected); },
      Escape: () => {
        if (this.#chosen?.isZoomed) this.#chosen.resetZoom();
        else if (this.#big !== null) this.#enlarge(this.#big);
      },
    };
    const controls = this.#controls;
    const arrow = (direction) => () => {
      if (ctrlKey) controls.neighbour(direction < 0);
      else if (shiftKey) controls.jumpShort(direction);
      else controls.step(direction);
    };
    const archive = {
      ' ': () => controls.toggle(),
      ArrowLeft: arrow(-1),
      ArrowRight: arrow(1),
      '+': () => controls.faster(1),
      '-': () => controls.faster(-1),
      Home: () => controls.first(),
      End: () => controls.latest(),
    };
    const name = key.length === 1 ? key.toLowerCase() : key;
    if (ctrlKey && !name.startsWith('Arrow')) return null;
    return always[name] ?? (controls ? archive[name] : null);
  }
}

/** What was dropped comes from outside: only a list of texts is taken. */
function carried(text) {
  try {
    const ids = JSON.parse(text);
    return Array.isArray(ids) ? ids.filter((id) => typeof id === 'string') : [];
  } catch {
    return [];
  }
}

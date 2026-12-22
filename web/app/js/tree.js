// The tree beside a view. It draws what the registry says and knows no kind of node by name.
import { fill, h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { sign } from '../../js/ui.js';
import { kindOf, keyOf, pathTo } from './nodes/registry.js';

/** A node with more children than this is closed until somebody opens it. */
const SHORT = 30;
/** So many children of one node are drawn; the rest is in the list of its view. */
const MOST = 100;
const STORE = 'bh.tree';

export class Tree {
  el = h('div', { class: 'tree', role: 'tree', 'aria-label': t('nav.tree') });
  #choose;
  /** What the user opened or closed, by key. */
  #open = new Map(kept());
  #rows = [];
  #drawn = null;
  #root = null;
  #state = null;
  #current = null;

  /** `choose(key)` runs when a node is chosen. */
  constructor(choose) {
    this.#choose = choose;
    this.el.addEventListener('click', (e) => this.#press(e));
    this.el.addEventListener('keydown', (e) => this.#key(e));
  }

  /** `current`: the key of the chosen node. */
  update(state, root, current) {
    if (current !== this.#current) {
      // The way to the chosen node is opened once, and may be closed again.
      const path = pathTo(state, root, current) ?? [];
      for (const node of path.slice(0, -1)) this.#open.set(keyOf(node), true);
      keep(this.#open);
    }
    this.#state = state;
    this.#root = root;
    const moved = current !== this.#current;
    this.#current = current;
    this.#draw();
    if (moved) this.#row(current)?.scrollIntoView({ block: 'nearest' });
  }

  #draw() {
    this.#rows = [];
    this.#collect(this.#root, 1, null);
    const drawn = JSON.stringify([this.#rows, this.#current]);
    if (drawn === this.#drawn) return;
    this.#drawn = drawn;
    const focused = this.el.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    const reachable = this.#rows.some((row) => row.key === this.#current) ? this.#current : this.#rows[0].key;
    fill(this.el, this.#rows.map((row) => this.#paint(row, row.key === reachable)));
    if (focused) this.#focus(focused);
  }

  #collect(node, level, parent) {
    const kind = kindOf(node);
    const key = keyOf(node);
    const children = kind.children(this.#state, node);
    const isOpen = children.length > 0 && (this.#open.get(key) ?? children.length <= SHORT);
    this.#rows.push({
      key, level, parent, label: kind.label(this.#state, node), icon: kind.icon(this.#state, node),
      state: kind.state(this.#state, node), open: children.length ? isOpen : null,
    });
    if (!isOpen) return;
    const shown = children.filter((child, i) => i < MOST || keyOf(child) === this.#current);
    for (const child of shown) this.#collect(child, level + 1, key);
    const left = children.length - shown.length;
    if (left) this.#rows.push({ key: `${key}#more`, level: level + 1, parent: key, label: t('tree.more', { n: left }), icon: 'more', state: null, open: null, more: true });
  }

  #paint(row, reachable) {
    const chosen = row.key === this.#current;
    const el = h('div', {
      class: 'node', role: 'treeitem', 'data-key': row.key, tabindex: reachable ? '0' : '-1',
      'aria-level': row.level, 'aria-selected': String(chosen), 'aria-expanded': row.open === null ? null : String(row.open),
      'aria-label': row.state && t('tree.name', { name: row.label, state: row.state.text }), 'data-tip': row.state?.text, 'data-tip-side': 'right',
    },
    h('span', { class: 'twist' }, row.open !== null && h('ak-icon', { name: 'next' })),
    sign(row.icon, row.state?.tone),
    h('span', { class: 'label', title: row.state ? null : row.label }, row.label));
    el.style.setProperty('--level', row.level - 1);
    return el;
  }

  #row(key) {
    return [...this.el.children].find((el) => el.dataset.key === key);
  }

  #focus(key) {
    const el = this.#row(key);
    if (!el) return;
    for (const other of this.el.children) other.tabIndex = other === el ? 0 : -1;
    el.focus();
  }

  #toggle(row) {
    this.#open.set(row.key, !row.open);
    keep(this.#open);
    this.#draw();
  }

  #take(row) {
    this.#choose(row.more ? row.parent : row.key);
  }

  #press(e) {
    const el = e.target.closest('.node');
    const row = this.#rows.find((one) => one.key === el?.dataset.key);
    if (!row) return;
    if (row.open !== null && e.target.closest('.twist')) this.#toggle(row);
    else this.#take(row);
  }

  #key(e) {
    const at = this.#rows.findIndex((row) => row.key === e.target.dataset.key);
    const row = this.#rows[at];
    if (!row || e.ctrlKey || e.metaKey || e.altKey) return;
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: this.#rows.length - 1 }[e.key];
    if (to !== undefined) this.#focus(this.#rows[to]?.key);
    else if (e.key === 'Enter' || e.key === ' ') this.#take(row);
    else if (e.key === 'ArrowRight' && row.open === false) this.#toggle(row);
    else if (e.key === 'ArrowRight' && row.open) this.#focus(this.#rows[at + 1].key);
    else if (e.key === 'ArrowLeft' && row.open) this.#toggle(row);
    else if (e.key === 'ArrowLeft' && row.parent) this.#focus(row.parent);
    else return;
    e.preventDefault();
  }
}

function kept() {
  try { return JSON.parse(sessionStorage.getItem(STORE)) ?? []; } catch { return []; }
}

function keep(open) {
  try { sessionStorage.setItem(STORE, JSON.stringify([...open])); } catch { /* storage is off */ }
}

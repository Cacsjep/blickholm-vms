// The tree beside a view. It draws what the registry says and knows no kind of node by name. Only the
// lines in sight and some around them are elements, so it may have thousands of nodes.
import { fill, h, setText } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { sign } from '../../js/ui.js';
import { kindOf, keyOf, pathTo } from './nodes/registry.js';
import { hasDevices } from './servers.js';
import { find, listAll, pieces, plain } from './tree-find.js';
import { CARRIED } from './viewing/cameras.js';

/** A node with more children than this is closed until somebody opens it. */
const SHORT = 30;
/** So many lines are drawn above and below those in sight. */
const MARGIN = 20;
/** The height of a line until one can be measured. */
const LINE = 29;
const STORE = 'bh.tree';

export class Tree {
  #list = h('div', { class: 'tree', role: 'tree', 'aria-label': t('nav.tree') });
  #said = h('p', { class: 'hint', 'aria-live': 'polite', hidden: true });
  #field = h('ak-field', { type: 'search', label: t('tree.search'), placeholder: t('tree.search.keys'), maxlength: 100 });
  el = h('div', { class: 'tree-column' }, this.#list, this.#said, this.#field);
  /** What is searched for, made `plain`; empty without a search. */
  #term = '';
  /** Every node for the search, made again when there is another answer of the server. */
  #all = { of: null, list: [] };
  /** Where the tree stood when the search began. */
  #before = null;
  #choose;
  #carries;
  /** What the user opened or closed, by key. */
  #open = new Map(kept());
  /** Every line, also those that are not drawn: `{ node, key, level, parent, open, match }`. */
  #rows = [];
  /** The lines that are drawn: from the first up to, not with, the last. */
  #from = 0;
  #to = 0;
  #drawn = null;
  /** The drawn lines by key, see `line`. */
  #lines = new Map();
  #line = LINE;
  /** The key of the line that the keyboard is on. */
  #active = null;
  /** The line to bring into sight as soon as the tree has a height. */
  #wanted = null;
  #above = h('div', { role: 'presentation' });
  #below = h('div', { role: 'presentation' });
  #root = null;
  #state = null;
  #current = null;

  /**
   * `choose({ key, carries }, how)` runs when a node is chosen: with a "press", a "double" one or a "key".
   * `term`: what is searched for at the start. `carries(node)`: the id of the camera that is dragged with a line.
   */
  constructor(choose, term = '', carries = () => null) {
    this.#choose = choose;
    this.#carries = carries;
    this.#list.addEventListener('dragstart', (e) => this.#drag(e));
    this.#list.addEventListener('click', (e) => this.#press(e));
    this.#list.addEventListener('keydown', (e) => this.#key(e));
    this.#list.addEventListener('scroll', () => this.#scrolled(), { passive: true });
    new ResizeObserver(() => this.#resized()).observe(this.#list);
    this.#field.addEventListener('input', () => this.#search(this.#field.value));
    this.#field.addEventListener('keydown', (e) => this.#fieldKey(e));
    if (!term) return;
    this.#field.value = term;
    this.#term = plain(term);
  }

  focusSearch() {
    this.#field.focus();
    this.#field.select();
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
    if (moved) this.#reveal(current);
  }

  /** Another text in the field. Without one the tree is again as it was before the search. */
  #search(text) {
    const term = plain(text);
    if (term === this.#term) return;
    if (!this.#term) this.#before = { top: this.#list.scrollTop, current: this.#current };
    this.#term = term;
    if (!this.#root) return;
    this.#draw();
    if (term) this.#scrollTo(0);
    else if (this.#before?.current === this.#current) this.#scrollTo(this.#before.top);
    else this.#reveal(this.#current);
  }

  #endSearch() {
    this.#field.value = '';
    this.#search('');
  }

  #collectFound() {
    const { things, system } = this.#state;
    if (this.#all.of !== system) this.#all = { of: system, list: listAll(this.#state, this.#root) };
    things.everything(system.servers.filter(hasDevices), () => !!this.#term);
    const { list } = this.#all;
    this.#rows = find(list, this.#term).map(({ node, key, level, parent, match, holds }) => ({
      node, key, level, parent: list[parent]?.key ?? null, open: holds || null, match,
    }));
    if (this.#rows.length) this.#say('');
    else this.#say(things.isReadingAll ? t('page.reading') : t('tree.search.none', { text: this.#field.value.trim() }));
  }

  #say(text) {
    setText(this.#said, text);
    this.#said.hidden = !text;
  }

  #look(node) {
    const kind = kindOf(node);
    return { label: kind.label(this.#state, node), icon: kind.icon(this.#state, node), state: kind.state(this.#state, node) };
  }

  #draw() {
    this.#rows = [];
    if (this.#term) {
      this.#collectFound();
    } else {
      this.#collect(this.#root, 1, null);
      this.#say('');
    }
    number(this.#rows);
    this.#state.things.watch('tree', this.#rows.filter(({ node, open }) => open && kindOf(node).isLazy).map(({ node }) => node));
    const has = (key) => this.#rows.some((row) => row.key === key);
    if (!this.#hasFocus() || !has(this.#active)) {
      this.#active = has(this.#current) ? this.#current : (this.#rows.find((row) => row.match) ?? this.#rows[0])?.key;
    }
    this.#paintLines();
  }

  #hasFocus() {
    return this.#list.contains(document.activeElement);
  }

  /** The lines in sight, `[first, last]`, the last one not included. */
  #inSight() {
    const view = this.#list.clientHeight;
    // The list may have become shorter than where it is scrolled to.
    const top = Math.min(this.#list.scrollTop, Math.max(0, this.#rows.length * this.#line - view));
    return [Math.floor(top / this.#line), Math.min(this.#rows.length, Math.ceil((top + view) / this.#line))];
  }

  /** Draws the lines in sight and those around them, unless they stand there already. */
  #paintLines() {
    const [first, last] = this.#inSight();
    this.#from = Math.max(0, first - MARGIN);
    this.#to = Math.min(this.#rows.length, last + MARGIN);
    const lines = this.#rows.slice(this.#from, this.#to).map((row) => ({ ...row, ...this.#look(row.node) }));
    for (const { node } of lines) kindOf(node).seen?.(this.#state, node);
    this.#above.style.height = `${this.#from * this.#line}px`;
    this.#below.style.height = `${(this.#rows.length - this.#to) * this.#line}px`;
    const drawn = JSON.stringify([lines, this.#current, this.#active, this.#term]);
    if (drawn === this.#drawn) return;
    this.#drawn = drawn;
    const focused = this.#hasFocus();
    this.#place(lines);
    // While the line of the keyboard is out of sight, the tree itself holds its place.
    const active = this.#row(this.#active);
    this.#list.tabIndex = active ? -1 : 0;
    if (focused) (active ?? this.#list).focus({ preventScroll: true });
  }

  #scrolled() {
    const [first, last] = this.#inSight();
    if (first < this.#from || last > this.#to) this.#paintLines();
  }

  /** Also runs when the tree comes into the page. */
  #resized() {
    if (!this.#list.clientHeight) return;
    this.#line = this.#list.querySelector('.node')?.getBoundingClientRect().height || this.#line;
    this.#paintLines();
    if (this.#wanted) this.#reveal(this.#wanted);
  }

  #scrollTo(top) {
    this.#list.scrollTop = top;
    this.#paintLines();
  }

  /** Scrolls no further than needed to have the line in sight. */
  #reveal(key) {
    const view = this.#list.clientHeight;
    this.#wanted = view ? null : key;
    const at = this.#rows.findIndex((row) => row.key === key);
    if (!view || at < 0) return;
    const top = at * this.#line;
    this.#scrollTo(Math.min(top, Math.max(this.#list.scrollTop, top + this.#line - view)));
  }

  #collect(node, level, parent) {
    const key = keyOf(node);
    const children = kindOf(node).children(this.#state, node);
    const isOpen = children.length > 0 && (this.#open.get(key) ?? (!kindOf(node).isLazy && children.length <= SHORT));
    this.#rows.push({ node, key, level, parent, open: children.length ? isOpen : null });
    if (isOpen) for (const child of children) this.#collect(child, level + 1, key);
  }

  /**
   * Puts the lines into the page. One that stays is never taken out, not even for a moment: the browser would say that
   * the resting pointer came to it anew, and its tooltip would open over the page.
   */
  #place(rows) {
    if (!this.#above.parentNode) fill(this.#list, this.#above, this.#below);
    const keys = new Set(rows.map(({ key }) => key));
    for (const [key, { el }] of this.#lines) {
      if (keys.has(key)) continue;
      // The kit takes a tooltip away when the pointer leaves, which it never does from a line that is gone.
      if (el.hasAttribute('aria-describedby')) el.dispatchEvent(new PointerEvent('pointerout', { bubbles: true }));
      el.remove();
      this.#lines.delete(key);
    }
    let next = this.#above.nextSibling;
    for (const row of rows) {
      if (!this.#lines.has(row.key)) this.#lines.set(row.key, line());
      const { el, update } = this.#lines.get(row.key);
      update(row, { isChosen: row.key === this.#current, isActive: row.key === this.#active, isCarried: !!this.#carries(row.node), term: row.match ? this.#term : '' });
      if (el === next) next = el.nextSibling;
      else this.#list.insertBefore(el, next);
    }
  }

  #row(key) {
    return this.#lines.get(key)?.el;
  }

  #focus(key) {
    if (!key) return;
    this.#active = key;
    this.#paintLines();
    this.#reveal(key);
    this.#row(key)?.focus({ preventScroll: true });
  }

  #toggle(row) {
    this.#open.set(row.key, !row.open);
    keep(this.#open);
    this.#draw();
  }

  #take(row, how = 'key') {
    const { press } = kindOf(row.node);
    if (press) press(this.#state, row.node);
    else this.#choose({ key: row.key, carries: this.#carries(row.node) }, how);
  }

  #drag(e) {
    const row = this.#rows.find((one) => one.key === e.target.closest?.('.node')?.dataset.key);
    const id = row && this.#carries(row.node);
    if (!id) return;
    e.dataTransfer.setData(CARRIED, JSON.stringify([id]));
    e.dataTransfer.effectAllowed = 'copyMove';
  }

  #press(e) {
    const el = e.target.closest('.node');
    const row = this.#rows.find((one) => one.key === el?.dataset.key);
    if (!row) return;
    this.#active = row.key;
    if (!this.#term && row.open !== null && e.target.closest('.twist')) this.#toggle(row);
    else this.#take(row, e.detail === 2 ? 'double' : 'press');
  }

  #key(e) {
    const at = this.#rows.findIndex((row) => row.key === this.#active);
    const row = this.#rows[at];
    if (!row || e.ctrlKey || e.metaKey || e.altKey) return;
    if (this.#term) {
      this.#foundKey(e, row);
      return;
    }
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

  /** In the results the arrows go from match to match, and above the first one is the field. */
  #foundKey(e, row) {
    const matches = this.#rows.filter((one) => one.match);
    const at = matches.indexOf(row);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: matches.length - 1 }[e.key];
    if (to !== undefined && to < 0) this.#field.focus();
    else if (to !== undefined) this.#focus(matches[to]?.key);
    else if (e.key === 'Enter' || e.key === ' ') this.#take(row);
    else if (e.key === 'Escape') this.#leaveSearch(e);
    else return;
    e.preventDefault();
  }

  #fieldKey(e) {
    if (!this.#term) return;
    const first = this.#rows.find((row) => row.match);
    if (e.key === 'ArrowDown') this.#focus(first?.key);
    else if (e.key === 'Enter' && first) this.#take(first);
    else if (e.key === 'Escape') this.#leaveSearch(e);
    else return;
    e.preventDefault();
  }

  /** Escape ends the search only; a second one is for what lies around the tree. */
  #leaveSearch(e) {
    e.stopPropagation();
    this.#endSearch();
    this.#field.focus();
  }
}

/** One line of the tree. `update` changes only what is another one, so what lies under the pointer stays. */
function line() {
  const arrow = h('ak-icon', { name: 'next' });
  const twist = h('span', { class: 'twist' });
  const label = h('span', { class: 'label' });
  const el = h('div', { class: 'node', role: 'treeitem', 'data-tip-side': 'right' }, twist, label);
  let icon = null;
  let drawnIcon = '';
  let drawnLabel = '';
  return {
    el,
    update(row, { isChosen, isActive, isCarried, term }) {
      const { state } = row;
      setAttributes(el, {
        'data-key': row.key, draggable: isCarried ? 'true' : null, tabindex: isActive ? 0 : -1,
        'aria-level': row.level, 'aria-posinset': row.place, 'aria-setsize': row.among, 'aria-selected': isChosen, 'aria-expanded': row.open,
        'aria-label': state ? t('tree.name', { name: row.label, state: state.text }) : null, 'data-tip': state ? state.text : null,
      });
      el.style.setProperty('--level', row.level - 1);
      if (row.open === null) arrow.remove();
      else if (!arrow.parentNode) twist.append(arrow);

      const nextIcon = `${row.icon} ${state?.tone ?? ''}`;
      if (nextIcon !== drawnIcon) {
        icon?.remove();
        icon = sign(row.icon, state?.tone);
        twist.after(icon);
        drawnIcon = nextIcon;
      }

      setAttributes(label, { title: state ? null : row.label });
      const nextLabel = JSON.stringify([row.label, term]);
      if (nextLabel === drawnLabel) return;
      drawnLabel = nextLabel;
      fill(label, pieces(row.label, term).map(([text, found]) => (found ? h('mark', {}, text) : text)));
    },
  };
}

/** Null takes an attribute away. */
function setAttributes(el, wanted) {
  for (const [name, value] of Object.entries(wanted)) {
    if (value === null || value === undefined) el.removeAttribute(name);
    else if (el.getAttribute(name) !== String(value)) el.setAttribute(name, value);
  }
}

/** Gives every line its place among those with the same parent: not all of them are in the page. */
function number(rows) {
  const among = new Map();
  for (const row of rows) {
    row.place = (among.get(row.parent) ?? 0) + 1;
    among.set(row.parent, row.place);
  }
  for (const row of rows) row.among = among.get(row.parent);
}

function kept() {
  try { return JSON.parse(sessionStorage.getItem(STORE)) ?? []; } catch { return []; }
}

function keep(open) {
  try { sessionStorage.setItem(STORE, JSON.stringify([...open])); } catch { /* storage is off */ }
}

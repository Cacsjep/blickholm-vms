// The shell: the tree at the side is the navigation, the view of the chosen node beside them. What is
// chosen stands in the address (address.js); without anything there it is the top.
import { fill, h, setText } from '../../js/dom.js';
import { dateTime, errorText, t } from '../../js/lang.js';
import { where } from './address.js';
import { keyOf, kindOf, nodeOf, pathTo } from './nodes/registry.js';
import { banner, comeIn, failure, loading, pill, sign } from '../../js/ui.js';
import { resizable } from '../../js/resizer.js';
import { hasDevices } from './servers.js';
import { Tree } from './tree.js';
import { userMenu } from './user-menu.js';
import { cameraOf } from './viewing/cameras.js';

/** Below this width the side is a drawer. The same number stands in shell.css. */
const NARROW = '(max-width: 900px)';

/** The widths of the side, in lines of the page. */
const WIDTHS = { least: 6, usual: 11, most: 16, rest: 12 };

/** The node at the top of the tree. A further area of the product becomes a node under it. */
const ROOT = { kind: 'system' };
/** The node that cameras of the tree are put into. */
const VIEWING = keyOf({ kind: 'viewing' });
/** The kinds that are read only when they are needed, so an address may name one that nobody has read yet. */
const SOUGHT = ['device', 'sensor'];

export class Shell {
  #app;
  #store;
  #acts;
  #view = null;
  /** What the main place shows: a node, or why it shows none. */
  #shown = null;
  #stale = null;
  #narrow = matchMedia(NARROW);
  #isOpen = false;
  #tree;
  #user;
  #side;
  #shade = h('div', { class: 'shade', hidden: true, onclick: () => this.#drawer(false) });
  #burger = h('button', { class: 'pill icon burger', type: 'button', 'aria-label': t('nav.open'), 'aria-expanded': 'false', onclick: () => this.#drawer(!this.#isOpen) }, h('ak-icon', { name: 'more' }));
  #icon = h('span', { class: 'kind' });
  #title = h('h1');
  /** In place of the title when the view itself says the name: what the node lies in. */
  #way = h('nav', { class: 'label way', 'aria-label': t('nav.way'), hidden: true });
  #note = h('div', { class: 'notes' });
  #place = h('div', { class: 'place' });
  #actions = h('div', { class: 'notch bc actions', hidden: true });
  #scroll;
  el;

  /** `search`: what the tree is searched for at the start. `side`: see `start` of `resizable`. */
  constructor(app, { search, side } = {}) {
    this.#app = app;
    this.#tree = new Tree((row, how) => this.#choose(row, how), search, (node) => cameraOf(this.#store.state, node)?.id);
    this.#store = app.store;
    this.#acts = app.acts;
    this.#user = userMenu(app);
    this.#side = h('div', { class: 'pane side' }, h('div', { class: 'surface' }, h('div', { class: 'side-in' },
      h('div', { class: 'product' }, h('span', { class: 'mark', 'aria-hidden': 'true' }), h('span', { class: 'label' }, t('product.name'))),
      this.#tree.el)));
    this.#scroll = h('div', { class: 'scroll pad' }, h('main', {}, this.#note, this.#place));
    const main = h('div', { class: 'pane' },
      h('div', { class: 'surface' }, this.#scroll),
      h('div', { class: 'heads' },
        h('div', { class: 'notch tl' }, this.#burger, this.#icon, this.#title, this.#way),
        h('div', { class: 'notch tr' }, this.#user.el)),
      this.#actions);
    this.el = h('div', { class: 'screen shell' },
      resizable(this.#side, main, { name: t('nav.resize'), store: 'bh.app.side', start: side, ...WIDTHS }), this.#shade);
    this.#store.addEventListener('change', this.#update);
    this.#acts.addEventListener('change', this.#update);
    addEventListener('hashchange', this.#update);
    addEventListener('keydown', this.#key);
    this.#narrow.addEventListener('change', this.#fold);
    this.#fold();
    this.#update();
  }

  stop() {
    this.#leaveView();
    this.#user.close();
    this.#store.removeEventListener('change', this.#update);
    this.#acts.removeEventListener('change', this.#update);
    removeEventListener('hashchange', this.#update);
    removeEventListener('keydown', this.#key);
    this.#narrow.removeEventListener('change', this.#fold);
  }

  /** Opens the view of a node. */
  go(key) {
    location.hash = `#/${key}`;
    this.#drawer(false);
  }

  /**
   * A node of the tree was chosen. A camera goes into the viewing area with a double click, and while that is open
   * also with the keyboard; a single click then opens nothing, because the pictures would be gone.
   */
  #choose({ key, carries }, how) {
    const isViewing = this.#where() === VIEWING;
    if (carries && (how === 'double' || (isViewing && how === 'key'))) {
      if (isViewing) this.#view?.put?.([carries]);
      else this.#app.viewing.put([carries]);
      this.go(VIEWING);
    } else if (!carries || !isViewing) this.go(key);
  }

  #where() {
    return where().key || keyOf(ROOT);
  }

  #update = () => {
    const { state } = this.#store;
    const key = this.#where();
    this.#paintStale(state);
    if (!state.system) {
      this.#tree.el.hidden = true;
      this.#showNothing(state.failure);
      return;
    }
    this.#tree.el.hidden = false;
    this.#tree.update(state, ROOT, key);
    const path = pathTo(state, ROOT, key);
    const node = path?.at(-1);
    if (!node) {
      this.#showMissing(state, key);
      return;
    }
    const kind = kindOf(node);
    this.#show(`node ${key}`, () => kind.detail(this.#app, node));
    this.#view.update?.(state);
    this.#name(kind.label(state, node), kind.icon(state, node), this.#view.hasHead ? path.slice(1, -1) : null);
  };

  #showNothing(problem) {
    this.#name(t('nav.system'), 'system');
    if (problem) this.#show(`failed ${problem.code} ${JSON.stringify(problem.values)}`, () => ({ el: failure(problem, () => this.#store.refresh()) }));
    else this.#show('loading', () => ({ el: loading() }));
  }

  /** The address names a node that is not there: removed, or the list could not be read. */
  #showMissing({ system, things }, key) {
    const node = nodeOf(key);
    const sought = !system.servers_error && SOUGHT.includes(node.kind) && things.seek(node, system.servers.filter(hasDevices));
    if (sought) {
      this.#name(t('page.reading'), 'info');
      if (sought.problem) this.#show(`unfound ${key} ${sought.problem.code}`, () => ({ el: failure(sought.problem, () => things.seekAgain(node)) }));
      else this.#show(`looking ${key}`, () => ({ el: loading() }));
      return;
    }
    const why = system.servers_error;
    this.#name(t('tree.missing'), 'info');
    if (why) this.#show(`unread ${why.code}`, () => ({ el: failure(why, () => this.#store.refresh()) }));
    else this.#show('missing', () => ({ el: h('ak-empty', { heading: t('tree.missing'), text: t('tree.missing.why') }, pill(t('tree.to_top'), () => this.go(keyOf(ROOT)))) }));
  }

  #show(what, make) {
    if (this.#shown === what) return;
    this.#leaveView();
    this.#shown = what;
    this.#view = make();
    const isFull = this.#view.full === true;
    this.#scroll.classList.toggle('full', isFull);
    this.#scroll.classList.toggle('pad', !isFull);
    fill(this.#place, comeIn(h('div', {}, this.#view.el)));
    fill(this.#actions, this.#view.actions);
    this.#actions.hidden = !this.#view.actions;
    this.#scroll.scrollTop = 0;
  }

  #leaveView() {
    const view = this.#view;
    this.#view = null;
    this.#shown = null;
    view?.stop?.();
  }

  /** `way`: the nodes that the shown one lies in, when its view has the name in a head of its own. */
  #name(text, icon, way = null) {
    setText(this.#title, text);
    this.#title.title = text;
    this.#title.hidden = !!way;
    this.#way.hidden = !way;
    if (way) icon = this.#paintWay(way);
    if (this.#icon.dataset.name !== icon) fill(this.#icon, sign(icon));
    this.#icon.dataset.name = icon;
    document.title = t('app.window', { view: text });
  }

  /** Gives the icon of the first one. */
  #paintWay(nodes) {
    const { state } = this.#store;
    const steps = nodes.map((node) => ({ key: keyOf(node), label: kindOf(node).label(state, node) }));
    const text = steps.map(({ label }) => label).join(' › ');
    const drawn = JSON.stringify(steps);
    if (this.#way.dataset.drawn !== drawn) fill(this.#way, steps.map(({ key, label }, at) => [at > 0 && ' › ', h('a', { href: `#/${key}` }, label)]));
    this.#way.dataset.drawn = drawn;
    this.#way.title = text;
    return kindOf(nodes[0]).icon(state, nodes[0]);
  }

  /** The last answer stays on the screen when a later one is missing, but it says so. */
  #paintStale({ system, failure: problem, at }) {
    const text = system && problem ? `${errorText(problem)} ${t('app.stale', { when: dateTime(at / 1000) })}` : null;
    if (text === this.#stale) return;
    this.#stale = text;
    fill(this.#note, text && banner('bad', text));
  }

  #drawer(on) {
    const open = on && this.#narrow.matches;
    const was = this.#isOpen;
    this.#isOpen = open;
    this.#side.classList.toggle('open', open);
    this.#side.inert = this.#narrow.matches && !open;
    this.#shade.hidden = !open;
    this.#burger.setAttribute('aria-expanded', String(open));
    if (open) this.#side.querySelector('.tree [tabindex="0"], .tree[tabindex="0"]')?.focus();
    else if (was) this.#burger.focus();
  }

  #fold = () => {
    this.#burger.hidden = !this.#narrow.matches;
    this.#drawer(false);
  };

  #key = (e) => {
    if (e.key === 'Escape' && this.#isOpen) this.#drawer(false);
    const typing = e.target.closest?.('input, textarea, [contenteditable]');
    const asked = (e.key === '/' && !typing && !e.ctrlKey && !e.metaKey && !e.altKey) || (e.key?.toLowerCase() === 'k' && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey);
    if (!asked || document.querySelector('dialog[open]') || this.#tree.el.hidden) return;
    e.preventDefault();
    this.#drawer(true);
    this.#tree.focusSearch();
  };
}

// The shell: navigation and tree at the side, the view of the chosen node beside them. What is
// chosen stands in the address as `#/<area>/<key of the node>`, or `#/<area>` for the top.
import { fill, h, setText } from '../../js/dom.js';
import { dateTime, errorText, t } from '../../js/lang.js';
import { AREAS } from './areas.js';
import { keyOf, kindOf, pathTo } from './nodes/registry.js';
import { banner, failure, loading, pill } from './parts.js';
import { Tree } from './tree.js';
import { userMenu } from './user-menu.js';

/** Below this width the side is a drawer. The same number stands in shell.css. */
const NARROW = '(max-width: 900px)';

export class Shell {
  #app;
  #store;
  #decisions;
  #view = null;
  /** What the main place shows: a node, or why it shows none. */
  #shown = null;
  #stale = null;
  #narrow = matchMedia(NARROW);
  #isOpen = false;
  #tree = new Tree((key) => this.go(key));
  #user;
  #rail = h('nav', { class: 'rail', 'aria-label': t('nav.areas') });
  #side;
  #shade = h('div', { class: 'shade', hidden: true, onclick: () => this.#drawer(false) });
  #burger = h('button', { class: 'pill icon burger', type: 'button', 'aria-label': t('nav.open'), 'aria-expanded': 'false', onclick: () => this.#drawer(!this.#isOpen) }, h('ak-icon', { name: 'more' }));
  #icon = h('ak-icon', { name: 'home' });
  #title = h('h1');
  #note = h('div', { class: 'notes' });
  #place = h('div');
  #actions = h('div', { class: 'notch bc actions', hidden: true });
  #scroll;
  el;

  constructor(app) {
    this.#app = app;
    this.#store = app.store;
    this.#decisions = app.decisions;
    this.#user = userMenu(app);
    this.#side = h('div', { class: 'pane side' }, h('div', { class: 'surface' }, h('div', { class: 'side-in' },
      h('div', { class: 'product' }, h('span', { class: 'mark', 'aria-hidden': 'true' }), h('span', { class: 'label' }, t('product.name'))),
      h('div', { class: 'areas' }, this.#rail, this.#tree.el))));
    this.#scroll = h('div', { class: 'scroll pad' }, h('main', {}, this.#note, this.#place));
    this.el = h('div', { class: 'screen shell' }, this.#side, this.#shade,
      h('div', { class: 'pane' },
        h('div', { class: 'surface' }, this.#scroll),
        h('div', { class: 'notch tl' }, this.#burger, this.#icon, this.#title),
        h('div', { class: 'notch tr' }, this.#user.el),
        this.#actions));
    this.#store.addEventListener('change', this.#update);
    this.#decisions.addEventListener('change', this.#update);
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
    this.#decisions.removeEventListener('change', this.#update);
    removeEventListener('hashchange', this.#update);
    removeEventListener('keydown', this.#key);
    this.#narrow.removeEventListener('change', this.#fold);
  }

  /** Opens the view of a node of the area that is open. */
  go(key) {
    location.hash = `#/${this.#where().area.name}/${key}`;
    this.#drawer(false);
  }

  #where() {
    const [, name, ...rest] = location.hash.split('/');
    const area = AREAS.find((one) => one.name === name) ?? AREAS[0];
    return { area, key: rest.join('/') || keyOf(area.root) };
  }

  #update = () => {
    const { state } = this.#store;
    const { area, key } = this.#where();
    this.#paintRail(area);
    this.#paintStale(state);
    if (!state.system) {
      this.#tree.el.hidden = true;
      this.#showNothing(state.failure);
      return;
    }
    this.#tree.el.hidden = false;
    this.#tree.update(state, area.root, key);
    const node = pathTo(state, area.root, key)?.at(-1);
    if (!node) {
      this.#showMissing(state);
      return;
    }
    const kind = kindOf(node);
    this.#name(kind.label(state, node), kind.icon(state, node));
    this.#show(`node ${key}`, () => kind.detail(this.#app, node));
    this.#view.update?.(state);
  };

  #showNothing(problem) {
    this.#name(t('nav.system'), 'home');
    if (problem) this.#show(`failed ${problem.code} ${JSON.stringify(problem.values)}`, () => ({ el: failure(problem, () => this.#store.refresh()) }));
    else this.#show('loading', () => ({ el: loading() }));
  }

  /** The address names a node that is not there: removed, or the list could not be read. */
  #showMissing({ system }) {
    const why = system.servers_error;
    this.#name(t('tree.missing'), 'info');
    if (why) this.#show(`unread ${why.code}`, () => ({ el: failure(why, () => this.#store.refresh()) }));
    else this.#show('missing', () => ({ el: h('ak-empty', { heading: t('tree.missing'), text: t('tree.missing.why') }, pill(t('tree.to_top'), () => this.go(keyOf(this.#where().area.root)))) }));
  }

  #show(what, make) {
    if (this.#shown === what) return;
    this.#leaveView();
    this.#shown = what;
    this.#view = make();
    fill(this.#place, h('div', { class: 'in' }, this.#view.el));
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

  #name(text, icon) {
    setText(this.#title, text);
    this.#title.title = text;
    if (this.#icon.getAttribute('name') !== icon) this.#icon.setAttribute('name', icon);
    document.title = t('app.window', { view: text });
  }

  /** The last answer stays on the screen when a later one is missing, but it says so. */
  #paintStale({ system, failure: problem, at }) {
    const text = system && problem ? `${errorText(problem)} ${t('app.stale', { when: dateTime(at / 1000) })}` : null;
    if (text === this.#stale) return;
    this.#stale = text;
    fill(this.#note, text && banner('bad', text));
  }

  #paintRail(area) {
    if (this.#rail.dataset.area === area.name) return;
    this.#rail.dataset.area = area.name;
    fill(this.#rail, AREAS.map((one) => h('button', {
      class: 'area', type: 'button', 'aria-current': one === area && 'page', onclick: () => { location.hash = `#/${one.name}`; },
    }, h('ak-icon', { name: one.icon }), h('span', { class: 'label' }, t(`nav.${one.name}`)))));
  }

  #drawer(on) {
    const open = on && this.#narrow.matches;
    const was = this.#isOpen;
    this.#isOpen = open;
    this.#side.classList.toggle('open', open);
    this.#side.inert = this.#narrow.matches && !open;
    this.#shade.hidden = !open;
    this.#burger.setAttribute('aria-expanded', String(open));
    if (open) this.#side.querySelector('[role=treeitem][tabindex="0"]')?.focus();
    else if (was) this.#burger.focus();
  }

  #fold = () => {
    this.#burger.hidden = !this.#narrow.matches;
    this.#drawer(false);
  };

  #key = (e) => {
    if (e.key === 'Escape' && this.#isOpen) this.#drawer(false);
  };
}

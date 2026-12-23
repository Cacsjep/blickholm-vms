// The areas of a page with much to set: a list at the side says how each area is, and only the chosen one is open.
import { h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { comeIn, sign } from '../../../js/ui.js';
import { keepTab, where } from '../address.js';

/**
 * `views`: `[{ name, label, icon, el }]`. The open one stands in the address, and behind it the one thing that is open
 * in it (`item`); the first one is an address without both. `above` stands over the list. `opened()` runs when another
 * one, or something else in it, is open.
 */
export function areaList(views, { above, opened }) {
  const { key } = where();
  const wanted = () => {
    const { tab, item } = where();
    return views.some(({ name }) => name === tab) ? { name: tab, item } : { name: views[0].name, item: '' };
  };
  let open = wanted();
  const parts = new Map(views.map(({ name, label, icon, el }) => {
    const text = h('span', { class: 'sub' });
    const needs = h('span', { class: 'area-needs', role: 'img', 'aria-label': t('area.needs'), 'data-tip': t('area.needs'), hidden: true }, sign('warn'));
    const link = h('a', { class: 'area', href: `#/${key}${name === views[0].name ? '' : `/${name}`}`, onclick: (e) => press(e, name) },
      sign(icon), h('span', { class: 'area-text' }, h('span', { class: 'title' }, label), text), needs);
    return [name, { text, needs, link, view: h('section', { 'aria-label': label }, el) }];
  }));

  /** Another tab of the browser is still opened as with every link. */
  function press(e, name) {
    if (e.button || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    go(name);
  }

  function paint() {
    for (const [name, { link, view }] of parts) {
      const isOpen = name === open.name;
      if (isOpen) link.setAttribute('aria-current', 'page');
      else link.removeAttribute('aria-current');
      if (isOpen && view.hidden) comeIn(view);
      view.hidden = !isOpen;
    }
  }

  function show(next) {
    if (next.name === open.name && next.item === open.item) return;
    open = next;
    paint();
    opened();
  }

  function go(name, item = '') {
    keepTab(name === views[0].name ? '' : name, item);
    show({ name, item });
  }

  const follow = () => { if (where().key === key) show(wanted()); };
  addEventListener('hashchange', follow);
  paint();
  return {
    el: h('div', { class: 'areas' }, h('nav', { class: 'areas-list', 'aria-label': t('detail.tabs') }, above, [...parts.values()].map(({ link }) => link)),
      h('div', { class: 'areas-view' }, [...parts.values()].map(({ view }) => view))),
    get open() { return open.name; },
    get item() { return open.item; },
    go,
    /** How an area is, in one line, and whether something in it wants to be looked at. */
    update(name, state, isNeeded = false) {
      const { text, needs } = parts.get(name);
      setText(text, state);
      needs.hidden = !isNeeded;
    },
    stop: () => removeEventListener('hashchange', follow),
  };
}

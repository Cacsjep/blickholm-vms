// What the pages of a server, a device and a camera are made of: the strip at the top that says what it is and how, the
// tabs below it, and sections beside each other.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { badge, caption, sign } from '../../../js/ui.js';
import { keepTab, where } from '../address.js';

/**
 * The strip at the top. `actions`: buttons, which lie at its end; it has no place for them while all are hidden.
 * `update({ icon, name, kind, state, doing, facts })`: `state` is a badge `{ text, tone }`, `doing` says what runs in its
 * place, and `facts` are `[label, text]`, those without a text are left out.
 */
export function headStrip(...actions) {
  const icon = h('span', { class: 'head-icon' });
  const name = h('h1');
  const kind = h('span', { class: 'sub' });
  const end = h('span', { class: 'head-state', 'aria-live': 'polite' });
  const facts = h('dl', { class: 'facts' });
  const drawn = {};
  /** Draws a part only when it is another one, so a text that is being selected stays. */
  const paint = (el, key, value, make) => {
    const next = JSON.stringify(value);
    if (drawn[key] !== next) fill(el, make());
    drawn[key] = next;
  };
  return {
    el: h('header', { class: 'head' }, h('div', { class: 'head-lead' }, icon, h('div', { class: 'head-name' }, name, kind), end), facts,
      actions.length > 0 && h('div', { class: 'head-acts' }, actions)),
    update(now) {
      paint(icon, 'icon', now.icon, () => sign(now.icon));
      setText(name, now.name);
      setText(kind, now.kind);
      paint(end, 'state', [now.state, now.doing], () => (now.doing ? h('ak-spinner', { label: now.doing }) : badge(now.state)));
      const known = now.facts.filter(([, text]) => text);
      facts.hidden = !known.length;
      paint(facts, 'facts', known, () => known.map(([label, text]) => h('div', {}, h('dt', {}, label), h('dd', {}, text))));
    },
  };
}

/**
 * Views in one place, `[{ name, label, el }]`. The open one stands in the address, the first one as an address without a
 * tab. `opened(name)` runs when another one is open.
 */
export function detailTabs(views, opened = () => {}) {
  const names = views.map(({ name }) => name);
  const wanted = () => (names.includes(where().tab) ? where().tab : names[0]);
  const el = h('ak-tabs', { label: t('detail.tabs'), value: wanted() }, views.map(({ name, label, el: view }) => h('section', { name, label }, view)));
  let open = el.value;
  const show = (name) => {
    if (name === open) return;
    open = name;
    if (el.value !== name) el.value = name;
    opened(name);
  };
  el.addEventListener('change', (e) => {
    // The controls in the views send this event too.
    if (e.target !== el) return;
    e.stopPropagation();
    keepTab(e.detail === names[0] ? '' : e.detail);
    show(e.detail);
  });
  const key = where().key;
  const follow = () => { if (where().key === key) show(wanted()); };
  addEventListener('hashchange', follow);
  return {
    el,
    get open() { return open; },
    stop: () => removeEventListener('hashchange', follow),
  };
}

/** A part with its caption, and at the end of that line what `end` is: how the part is. `title`: a text, or a caption. */
export const section = (title, end, ...kids) => h('section', {}, h('div', { class: 'caprow' }, typeof title === 'string' ? caption(title) : title, end), kids);

export const beside = (...kids) => h('div', { class: 'beside' }, kids);

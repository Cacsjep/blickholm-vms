// Says on a fresh management server that the administrator is still to be created on its web page.
import { call } from '../../js/api.js';
import { fill, h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { group } from '../../js/ui.js';
import { webPageButton } from './program.js';

/** With every so many a status it is asked whether it is still needed. */
const EVERY = 3;

export function setupStrip(app) {
  const el = h('div');
  const open = webPageButton('primary');
  let round = 0;
  let shown = null;
  const paint = (needed) => {
    if (needed === shown) return;
    shown = needed;
    fill(el, needed && h('div', { class: 'notes' },
      group(h('div', { class: 'row' },
        h('span', { class: 'grow' },
          h('span', { class: 'title' }, t('setup.title')),
          h('span', { class: 'sub' }, t('setup.hint'))))),
      h('div', { class: 'acts' }, open)));
  };
  return {
    el,
    get isShown() { return !!shown; },
    /** The button is the main one of the view only while no form is open. */
    setLead(on) { open.classList.toggle('primary', on); },
    async update() {
      if (app.kind !== 'management' || round++ % EVERY) return;
      try {
        const { needed } = await call('GET', '/local/setup');
        paint(needed);
      } catch {
        paint(false); // without a database nobody knows yet, and that part says why
      }
    },
  };
}

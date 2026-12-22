// The frame of everything before the shell: a card with the mark and the name, and the two
// switches below it.
import { h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { languageSwitch, themeSwitch } from '../../js/switches.js';
import { comeIn } from '../../js/ui.js';

/** `wide` for a card with steps. */
export function entry(app, content, { wide = false } = {}) {
  return h('main', { class: 'entry' },
    comeIn(h('div', { class: `card${wide ? ' wide' : ''}` },
      h('header', { class: 'brand' }, h('h1', {}, t('product.name')), h('span', { class: 'mark', 'aria-hidden': 'true' })),
      content)),
    h('footer', { class: 'look' }, languageSwitch(() => app.repaint()), themeSwitch()));
}

/** Tells the browser what a field holds, so that it can fill in and keep the password. */
export function nameField(field, name, autocomplete) {
  const input = field.querySelector('input');
  input.name = name;
  input.autocomplete = autocomplete;
}

// The menu of the signed-in user: language, theme and signing out.
import { h } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { languageSwitch, themeSwitch } from '../../js/switches.js';
import { openPopup } from '../../kit/core/popup.js';
import { pill, run, say } from '../../js/ui.js';

const strip = (text, control) => h('div', { class: 'row' }, h('span', { class: 'grow' }, text), control);

/** `{ el, close }`. */
export function userMenu(app) {
  let hide = null;
  const out = pill(t('user.sign_out'), () => run(out, t('user.signing_out'), async () => {
    try {
      await app.signOut();
    } catch (problem) {
      if (app.user) say(errorText(problem), 'bad');
    }
  }));
  const panel = h('div', { class: 'user-panel', role: 'dialog', 'aria-label': t('user.menu'), popover: 'manual' },
    h('div', { class: 'group' },
      h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, app.user.name), h('span', { class: 'sub' }, t(`user.role.${app.user.role}`)))),
      strip(t('foot.language'), languageSwitch(() => app.repaint())),
      strip(t('foot.theme'), themeSwitch())),
    h('div', { class: 'acts' }, out));
  const button = h('button', { class: 'pill user', type: 'button', 'aria-haspopup': 'dialog', 'aria-expanded': 'false', onclick: () => (hide ? close() : open()) },
    h('span', { class: 'label' }, app.user.name), h('ak-icon', { name: 'down' }));

  function open() {
    hide = openPopup(panel, button, { align: 'end', onClose: closed });
    button.setAttribute('aria-expanded', 'true');
    panel.querySelector('button')?.focus();
  }

  function closed(reason) {
    hide = null;
    button.setAttribute('aria-expanded', 'false');
    if (reason === 'escape') button.focus();
  }

  function close() {
    hide?.();
    closed();
  }

  return { el: h('div', { class: 'user-menu' }, button, panel), close };
}

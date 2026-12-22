// The two switches every surface has, as icons: the language and the theme.
import '../kit/elements/choice.js';
import '../kit/elements/select.js';
import { h } from './dom.js';
import { icon } from './icons.js';
import { chooseLanguage, language, LANGUAGES, t } from './lang.js';
import { chooseTheme, theme, THEMES } from './theme.js';

const THEME_ICONS = {
  system: () => icon('screen'),
  dark: () => h('ak-icon', { name: 'moon' }),
  light: () => h('ak-icon', { name: 'sun' }),
};

/** Gives a button that shows only an icon its name, for the eye that rests on it and for a reader. */
function name(button, text) {
  button.setAttribute('aria-label', text);
  button.setAttribute('data-tip', text);
}

/** `changed` runs with the name of the language when its texts are there. */
export function languageSwitch(changed) {
  const menu = h('ak-menu', { class: 'small', label: t('foot.language') },
    LANGUAGES.map((each) => h('option', { value: each, icon: each === language() && 'check' }, t(`language.${each}`))));
  // The kit's menu draws only its own icons, so ours is put in after each time it has drawn.
  const paint = menu.paint.bind(menu);
  menu.paint = () => {
    paint();
    const button = menu.querySelector('button');
    button.replaceChildren(icon('globe'));
    name(button, t('foot.language'));
  };
  menu.addEventListener('select', async (e) => {
    e.stopPropagation();
    if (e.detail === language()) return;
    await chooseLanguage(e.detail);
    changed(e.detail);
  });
  return menu;
}

export function themeSwitch() {
  const el = h('ak-seg', { label: t('foot.theme'), value: theme() }, THEMES.map((each) => h('option', { value: each })));
  // Before the kit measures the buttons for the mark of the chosen one, they get their icons.
  const painted = el.painted.bind(el);
  el.painted = () => {
    el.querySelectorAll('button[data-at]').forEach((button, at) => {
      button.replaceChildren(THEME_ICONS[THEMES[at]]());
      name(button, t(`theme.${THEMES[at]}`));
    });
    painted();
  };
  el.addEventListener('change', (e) => {
    e.stopPropagation();
    chooseTheme(e.detail);
  });
  return el;
}

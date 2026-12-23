// Finds a setting by its name, wherever on the page it is.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';

const MOST = 12;
/** How long the found setting is framed, in milliseconds. */
const SHOWN = 2500;

/** Other words for a setting, from the language file; most have none. */
function wordsFor(key) {
  const text = t(`find.words.${key}`);
  return text === `find.words.${key}` ? '' : text;
}

/** `settings()`: all of them now, `[{ key, label, place, el, open() }]`. `place`: where it is, in words. `open()` brings it onto the page. */
export function finder(settings) {
  const field = h('ak-field', { type: 'search', label: t('find.label'), placeholder: t('find.label') });
  const list = h('div', { class: 'found', role: 'group', 'aria-label': t('find.found'), hidden: true });
  const el = h('div', { class: 'finder' }, field, list);

  function reveal({ el: strip, open }) {
    field.value = '';
    find();
    open();
    const more = strip.closest('details');
    if (more) more.open = true;
    strip.scrollIntoView({ block: 'center' });
    strip.classList.add('found-here');
    setTimeout(() => strip.classList.remove('found-here'), SHOWN);
    strip.querySelector('input, [role="switch"], button:not(.back)')?.focus({ preventScroll: true });
  }

  const entry = (one) => h('button', { class: 'row two', type: 'button', onclick: () => reveal(one) },
    h('span', { class: 'grow' }, h('span', { class: 'title' }, one.label), h('span', { class: 'sub' }, one.place)));

  function find() {
    const text = field.value.trim();
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    const fits = ({ key, label, place }) => {
      const all = `${label} ${place} ${wordsFor(key)}`.toLowerCase();
      return words.every((word) => all.includes(word));
    };
    const found = words.length ? settings().filter(fits).slice(0, MOST) : [];
    list.hidden = !words.length;
    fill(list, words.length > 0 && !found.length ? h('p', { class: 'hint', role: 'status' }, t('find.none', { text })) : found.map(entry));
  }

  field.addEventListener('input', find);
  el.addEventListener('focusin', () => { if (list.hidden) find(); });
  el.addEventListener('focusout', (e) => { if (!el.contains(e.relatedTarget)) list.hidden = true; });
  el.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      field.value = '';
      find();
      field.focus();
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    const all = [...list.querySelectorAll('button')];
    if (!step || !all.length) return;
    e.preventDefault();
    const to = all.indexOf(document.activeElement) + step;
    if (to < 0) field.focus();
    else all[Math.min(to, all.length - 1)].focus();
  });
  return el;
}

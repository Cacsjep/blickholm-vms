// The scenes of the tray window side by side, each a frame with the real page and fake data.
// `?theme=system|dark|light|both` and `?lang=en|de|both` choose which frames there are,
// `?scene=<name>,<name>` only some of the scenes, `?width=320` another width of the window,
// `?region=US` how dates and numbers are written.
import '../../js/kit.js';
import { fill, h } from '../../js/dom.js';
import { LANGUAGES, startLanguage, t } from '../../js/lang.js';
import { SCENES } from './scenes.js';

const THEMES = ['dark', 'light'];
/** A frame that does not finish must not keep the ones after it away. */
const PATIENCE = 3000;

const query = new URLSearchParams(location.search);
const theme = query.get('theme') ?? 'both';
const lang = query.get('lang') ?? 'en';
const region = query.get('region');
const size = { width: query.get('width') ?? 420, height: query.get('height') ?? 640 };
const only = query.get('scene')?.split(',') ?? Object.keys(SCENES);

try {
  await startLanguage();
  await show();
} catch (problem) {
  // An empty page would say nothing about what is wrong with it.
  document.getElementById('choice').append(h('pre', {}, `${problem.stack ?? problem}`));
}

async function show() {
  fill(document.getElementById('choice'), h('h1', {}, t('gallery.title')),
    chooser('theme', theme, [...THEMES, 'both'], (name) => t(name === 'both' ? 'gallery.both' : `theme.${name}`)),
    chooser('lang', lang, [...LANGUAGES, 'both'], (name) => t(name === 'both' ? 'gallery.both' : `language.${name}`)));
  const themes = theme === 'both' ? THEMES : [theme];
  const languages = lang === 'both' ? LANGUAGES : [lang];
  const frames = only.flatMap((scene) => languages.flatMap((language) => themes.map((name) => ({ scene, lang: language, theme: name }))));
  const windows = frames.map((frame) => ({ frame, el: h('iframe', { ...size, title: Object.values(frame).join(', ') }) }));
  fill(document.getElementById('scenes'), windows.map(({ frame, el }) => h('figure', {}, h('figcaption', { class: 'cap mono' }, frame.scene), el)));
  // One after the other: all at once is hundreds of files, and the page itself stays unpainted
  // until they are there.
  for (const { frame, el } of windows) await load(el, frame);
}

function load(el, { scene, ...look }) {
  return new Promise((done) => {
    el.addEventListener('load', done, { once: true });
    setTimeout(done, PATIENCE);
    el.src = `index.html?${new URLSearchParams({ fake: scene, ...look, ...(region && { region }) })}`;
  });
}

function chooser(name, value, options, text) {
  const el = h('ak-seg', { label: t(`gallery.${name}`), value }, options.map((option) => h('option', { value: option }, text(option))));
  el.addEventListener('change', (e) => {
    query.set(name, e.detail);
    location.search = query;
  });
  return el;
}

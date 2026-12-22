// The scenes of the web page, each a frame with the real page and fake data, loaded one after the
// other. `?scene=<name>,<name>` only some of them, `?theme=dark|light`, `?lang=en|de`, `?region=US`,
// `?search=rec-1` what the tree of `system-many` is searched for, `?width=390&height=800` another size
// of the window. `shell-long-names` is there in German, once as wide as the others and once 900 wide. The wizard is there once for each step.
import '../../js/kit.js';
import { fill, h } from '../../js/dom.js';
import { startLanguage, t } from '../../js/lang.js';
import { SCENES } from './scenes.js';

/** A page of its own, once in each theme. */
const ICONS = 'icons';
const ICONS_SIZE = { width: 340, height: 480 };
const STEPS = ['language', 'administrator', 'summary'];
/** A frame that does not finish must not keep the ones after it away. */
const PATIENCE = 5000;

const query = new URLSearchParams(location.search);
const look = { theme: query.get('theme') ?? 'dark', lang: query.get('lang') ?? 'en', ...(query.has('region') && { region: query.get('region') }) };
const size = { width: query.get('width') ?? 1280, height: query.get('height') ?? 800 };
const names = query.get('scene')?.split(',') ?? [...Object.keys(SCENES), ICONS];

try {
  await startLanguage();
  await show();
} catch (problem) {
  // An empty page would say nothing about what is wrong with it.
  document.getElementById('choice').append(h('pre', {}, `${problem.stack ?? problem}`));
}

async function show() {
  fill(document.getElementById('choice'), h('h1', {}, t('app.gallery')));
  const frames = names.flatMap(framesOf);
  const windows = frames.map((frame) => ({ frame, el: h('iframe', { ...(frame.fake === ICONS ? ICONS_SIZE : size), ...(frame.width && { width: frame.width }), title: Object.values(frame).join(', ') }) }));
  fill(document.getElementById('scenes'), windows.map(({ frame, el }) => h('figure', {}, h('figcaption', { class: 'cap mono' }, Object.values(frame).join(' ')), el)));
  for (const { frame, el } of windows) await load(el, frame);
}

function framesOf(fake) {
  if (fake === ICONS) return ['dark', 'light'].map((theme) => ({ fake, theme }));
  if (fake === 'shell-long-names') return [{ fake, lang: 'de' }, { fake, lang: 'de', width: 900 }];
  if (fake === 'system-many') return query.has('search') ? [{ fake, search: query.get('search') }] : [{ fake }, { fake, search: 'rec-1' }];
  return fake === 'setup-needed' ? STEPS.map((step) => ({ fake, step })) : [{ fake }];
}

function load(el, frame) {
  return new Promise((done) => {
    el.addEventListener('load', done, { once: true });
    setTimeout(done, PATIENCE);
    el.src = `${frame.fake === ICONS ? 'icons' : 'index'}.html?${new URLSearchParams({ ...look, ...frame })}`;
  });
}

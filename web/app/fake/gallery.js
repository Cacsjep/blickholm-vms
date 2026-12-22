// The scenes of the web page, each a frame with the real page and fake data, loaded one after the
// other. `?scene=<name>,<name>` only some of them, `?theme=dark|light`, `?lang=en|de`,
// `?width=390&height=800` another size of the window. The wizard is there once for each step.
import '../../js/kit.js';
import { fill, h } from '../../js/dom.js';
import { startLanguage, t } from '../../js/lang.js';
import { SCENES } from './scenes.js';

const STEPS = ['language', 'administrator', 'summary'];
/** A frame that does not finish must not keep the ones after it away. */
const PATIENCE = 5000;

const query = new URLSearchParams(location.search);
const look = { theme: query.get('theme') ?? 'dark', lang: query.get('lang') ?? 'en' };
const size = { width: query.get('width') ?? 1280, height: query.get('height') ?? 800 };
const names = query.get('scene')?.split(',') ?? Object.keys(SCENES);

try {
  await startLanguage();
  await show();
} catch (problem) {
  // An empty page would say nothing about what is wrong with it.
  document.getElementById('choice').append(h('pre', {}, `${problem.stack ?? problem}`));
}

async function show() {
  fill(document.getElementById('choice'), h('h1', {}, t('app.gallery')));
  const frames = names.flatMap((fake) => (fake === 'setup-needed' ? STEPS.map((step) => ({ fake, step })) : [{ fake }]));
  const windows = frames.map((frame) => ({ frame, el: h('iframe', { ...size, title: Object.values(frame).join(', ') }) }));
  fill(document.getElementById('scenes'), windows.map(({ frame, el }) => h('figure', {}, h('figcaption', { class: 'cap mono' }, Object.values(frame).join(' ')), el)));
  for (const { frame, el } of windows) await load(el, frame);
}

function load(el, frame) {
  return new Promise((done) => {
    el.addEventListener('load', done, { once: true });
    setTimeout(done, PATIENCE);
    el.src = `index.html?${new URLSearchParams({ ...frame, ...look })}`;
  });
}

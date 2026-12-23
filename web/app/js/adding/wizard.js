// Adding a camera: how it is spoken to, where it is, how to sign in, the summary, and then what the recording server
// does with it. Nothing is stored before the summary is confirmed. Whoever leaves later finds the device in the tree.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { comeIn, pill } from '../../../js/ui.js';
import { connecting } from './connecting.js';
import { Search } from './search.js';
import { address, driver, login, summary } from './steps.js';

/**
 * A step is a function of `(wizard, entered)` that gives `{ el, next, work, shown, stop }`. `next`: the text of the main
 * button, null for none. `work()`: resolves to whether the wizard may go on.
 */
const STEPS = { driver, address, login, summary, connecting };
const NAMES = Object.keys(STEPS);

/** `given`: what a scene of the gallery begins with. */
export function addCamera(app, server, given = {}) {
  const entered = { step: NAMES[0], driver: 'onvif', address: '', port: 0, path: '', name: '', login: '', password: '', ...given };
  const steps = h('ol', { class: 'steps' });
  const body = h('div');
  const back = pill(t('wizard.back'), () => go(at() - 1));
  const next = pill('', forward, { kind: 'primary' });
  back.slot = 'foot';
  next.slot = 'foot';
  const dialog = h('ak-dialog', { class: 'roomy', label: t('adding.title', { server: server.name }) }, steps, body, back, next);
  let step = null;
  const at = () => NAMES.indexOf(entered.step);

  const self = {
    app,
    server,
    search: new Search(server),
    button: next,
    back,
    /** Back to the step a failure belongs to, with its sentence. */
    fail(name, problem) {
      entered.problem = problem;
      go(NAMES.indexOf(name));
    },
    close: () => dialog.close(),
  };

  async function forward() {
    if (next.disabled) return;
    const now = step;
    back.disabled = true;
    const isGood = await now.work();
    back.disabled = false;
    if (isGood && step === now && at() < NAMES.length - 1) go(at() + 1);
  }

  function go(to) {
    entered.step = NAMES[to];
    paint();
    step.shown?.();
  }

  function paint() {
    step?.stop?.();
    fill(steps, NAMES.map((name, i) => h('li', { 'aria-current': i === at() && 'step', class: i < at() ? 'done' : '' },
      h('span', { class: `go${i === at() ? ' now' : ''}` }, i < at() ? h('ak-icon', { name: 'check', label: t('step.done') }) : String(i + 1)),
      h('span', { class: 'name' }, t(`adding.${name}`)))));
    step = STEPS[entered.step](self, entered);
    entered.problem = null;
    fill(body, comeIn(h('div', {}, step.el)));
    back.hidden = at() === 0;
    next.hidden = step.next === null;
    fill(next, step.next ?? t('wizard.next'));
  }

  dialog.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && e.target.matches?.('input') && !next.hidden) forward();
  });
  dialog.addEventListener('close', (e) => {
    // The lists in the form send this event too.
    if (e.target !== dialog) return;
    step?.stop?.();
    setTimeout(() => dialog.remove(), 400); // after it has faded
  });
  paint();
  document.body.append(dialog);
  dialog.open();
  step.shown?.();
}

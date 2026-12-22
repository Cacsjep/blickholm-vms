// The first set-up: one step after the other, nothing is changed before the summary is confirmed.
// `entered` holds what was typed, so going back or changing the language loses nothing.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { entry } from '../entry.js';
import { pill } from '../../../js/ui.js';
import { administrator } from './administrator.js';
import { language } from './language.js';
import { summary } from './summary.js';

/**
 * A step is a function of `(wizard, entered)` that gives `{ el, next, work, shown }`. `next`: the
 * text of the main button. `work()`: resolves to whether the wizard may go on.
 */
const STEPS = { language, administrator, summary };
const NAMES = Object.keys(STEPS);

export function wizard(app, entered) {
  const steps = h('ol', { class: 'steps' });
  const body = h('div');
  const back = pill(t('wizard.back'), () => go(at() - 1));
  const place = h('span', { class: 'sec' });
  const next = h('button', { class: 'pill primary', type: 'submit' });
  const form = h('form', { novalidate: true, onsubmit: forward },
    h('p', { class: 'head' }, t('wizard.title')), steps, body,
    h('div', { class: 'wizard-foot' }, back, place, next));
  let step = null;
  const at = () => NAMES.indexOf(entered.step);

  const self = {
    app,
    button: next,
    /** Back to the step a failure belongs to, with its sentence. */
    fail(name, problem) {
      entered.problem = problem;
      go(NAMES.indexOf(name));
    },
  };

  async function forward(e) {
    e.preventDefault();
    if (next.disabled) return;
    const now = step;
    back.disabled = true;
    const good = await now.work();
    back.disabled = false;
    if (good && step === now && at() < NAMES.length - 1) go(at() + 1);
  }

  function go(to) {
    entered.step = NAMES[to];
    paint();
    step.shown?.();
  }

  function paint() {
    fill(steps, NAMES.map((name, i) => h('li', { 'aria-current': i === at() && 'step', class: i < at() ? 'done' : '' },
      h('span', { class: `go${i === at() ? ' now' : ''}` }, i < at() ? h('ak-icon', { name: 'check', label: t('step.done') }) : String(i + 1)),
      h('span', { class: 'name' }, t(`wizard.${name}`)))));
    step = STEPS[entered.step](self, entered);
    entered.problem = null;
    fill(body, h('div', { class: 'in' }, step.el));
    back.hidden = at() === 0;
    fill(place, t('wizard.place', { n: at() + 1, all: NAMES.length }));
    fill(next, step.next ?? t('wizard.next'));
  }

  if (at() < 0) entered.step = NAMES[0];
  paint();
  return { el: entry(app, form, { wide: true }), shown: () => step.shown?.() };
}

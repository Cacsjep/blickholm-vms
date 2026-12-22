// Work that goes through steps, shown as strips: what is done, what runs now, what is still to come.
import { fill, h, setText } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { badge } from '../../js/ui.js';

const TONES = { done: 'on', person: 'warn', bad: 'bad', wait: '' };

/** `set(at, state, text)`: `state` is wait, now, person (somebody has to act), done or bad. */
export function stepList(titles) {
  const steps = titles.map((title) => {
    const sub = h('span', { class: 'sub', hidden: true });
    const grow = h('span', { class: 'grow' }, h('span', { class: 'title' }, title), sub);
    return { el: h('div', { class: 'row' }, grow), grow, sub, state: null };
  });
  const set = (at, state, text = '') => {
    const step = steps[at];
    setText(step.sub, text);
    step.sub.hidden = !text;
    if (step.state === state) return;
    step.state = state;
    const label = t(`step.${state}`);
    const end = state === 'now' ? h('ak-spinner', { label }) : badge({ text: label, tone: TONES[state] });
    step.el.classList.toggle('wait', state === 'wait');
    fill(step.el, step.grow, end);
  };
  steps.forEach((_, at) => set(at, 'wait'));
  return { el: h('div', { class: 'group', 'aria-live': 'polite' }, steps.map((step) => step.el)), set };
}

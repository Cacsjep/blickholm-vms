// Strips that several views of devices and cameras show.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { badge, banner, pill, run, sign, value } from '../../../js/ui.js';
import { keyOf } from '../nodes/registry.js';
import { stepText, thingBadge } from '../states.js';

export const fact = (label, text) => h('div', { class: 'row' }, h('span', { class: 'grow' }, label), value(text));

/** How a thing is: a badge, or the step it is in. */
export function stateMark() {
  const el = h('span', { 'aria-live': 'polite' });
  let drawn = '';
  return {
    el,
    update(state) {
      const next = JSON.stringify([state.state, state.step]);
      if (next === drawn) return;
      drawn = next;
      fill(el, state.state === 'applying' ? h('ak-spinner', { label: stepText(state.step) }) : badge(thingBadge(state)));
    },
  };
}

/** Why a thing is not well, while it is not. `buttons` stand beside the cause. */
export function stateCause(...buttons) {
  const el = h('div', { class: 'notes', 'aria-live': 'polite' });
  let drawn = '';
  return {
    el,
    update(state) {
      const error = state.state === 'failed' ? state.error : null;
      const next = JSON.stringify(error);
      if (next === drawn) return;
      drawn = next;
      fill(el, error && banner('bad', errorText(error), buttons));
    },
  };
}

/** The same state for the strip at the top of a page, see `headStrip`. */
export const headState = (state) => ({ state: thingBadge(state), doing: state.state === 'applying' ? stepText(state.step) : '' });

/** Has the recording server try a device now, with the streams of its cameras. `device()`: which one. `after()` reads anew. */
export function retryButton(acts, device, after = () => {}) {
  const el = pill(t('action.device.retry.label'), () => run(el, t('device.retry.doing'), async () => {
    if (await acts.press('device.retry', device())) await after();
  }));
  return el;
}

/** Sentences as banners, drawn anew only when they are other ones. */
export function warnings() {
  const el = h('div', { class: 'notes' });
  let drawn = '';
  return {
    el,
    update(sentences) {
      const next = sentences.join('\n');
      if (next === drawn) return;
      drawn = next;
      fill(el, sentences.map((sentence) => banner('warn', sentence)));
    },
  };
}

/** A strip that leads to a camera or a device, with its state. For `rowList`. */
export function linkRow(kind, icon, id) {
  const name = h('span', { class: 'title' });
  const end = h('span', { class: 'pocket' });
  let drawn = '';
  return {
    el: h('a', { class: 'row', href: `#/${keyOf({ kind, id })}` }, h('span', { class: 'cut start' }, h('span', { class: 'go' }, sign(icon))), h('span', { class: 'grow' }, name), end),
    update({ name: text, state }) {
      setText(name, text);
      if (state.state === drawn) return;
      drawn = state.state;
      fill(end, badge(thingBadge(state)));
    },
  };
}

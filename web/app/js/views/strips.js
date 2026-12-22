// Strips that several views of devices and cameras show.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { badge, banner, pill, run, sign, value } from '../../../js/ui.js';
import { keyOf } from '../nodes/registry.js';
import { stepText, thingBadge } from '../states.js';

export const fact = (label, text) => h('div', { class: 'row' }, h('span', { class: 'grow' }, label), value(text));

/** The state of a thing as a strip, and below it why it is so. `buttons` stand beside the cause. */
export function stateStrip(label, ...buttons) {
  const end = h('span', { class: 'pocket' });
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  let drawn = '';
  return {
    el: h('div', {}, h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, label), end)), said),
    update(state) {
      const next = JSON.stringify(state);
      if (next === drawn) return;
      drawn = next;
      fill(end, state.state === 'applying' ? h('ak-spinner', { label: stepText(state.step) }) : badge(thingBadge(state)));
      fill(said, state.state === 'failed' && banner('bad', errorText(state.error), buttons));
    },
  };
}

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

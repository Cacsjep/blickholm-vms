// The parts of a service as strips: how each is, since when, and why it is not well.
import { fill, h, setText } from '../../../js/dom.js';
import { dateTime, partName, t } from '../../../js/lang.js';
import { partBadge, partText } from '../../../js/health.js';
import { badge } from '../../../js/ui.js';

/** `{ el, update(parts) }`. */
export function partsList() {
  const el = h('div', { class: 'group' });
  const strips = new Map();

  function make(name) {
    const reason = h('span', { class: 'sub' });
    const since = h('span', { class: 'sub' });
    const end = h('span', { class: 'pocket' });
    const strip = h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, partName(name)), reason, since), end);
    return {
      el: strip,
      update(part) {
        const state = partBadge(part);
        const text = partText(part);
        setText(reason, text);
        reason.hidden = !text;
        setText(since, t('part.since', { when: dateTime(part.since) }));
        since.hidden = part.state === 'ok';
        if (end.textContent !== state.text) fill(end, badge(state));
      },
    };
  }

  return {
    el,
    update(parts) {
      const names = new Set(parts.map((part) => part.name));
      for (const [name, strip] of strips) {
        if (names.has(name)) continue;
        strip.el.remove();
        strips.delete(name);
      }
      parts.forEach((part, at) => {
        if (!strips.has(part.name)) strips.set(part.name, make(part.name));
        const strip = strips.get(part.name);
        if (el.children[at] !== strip.el) el.insertBefore(strip.el, el.children[at] ?? null);
        strip.update(part);
      });
    },
  };
}

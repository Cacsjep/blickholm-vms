// A strip that unfolds in place: what it is and how it stands at a glance, the rest when asked.
import { fill, h, setText } from '../../js/dom.js';
import { badge, comeIn } from '../../js/ui.js';

/**
 * `make()` builds what is inside each time it opens: `{ el, update?(state), saysWhy? }`. With
 * `saysWhy` the inside tells the cause itself, so the strip does not repeat it.
 */
export class Fold {
  #inside = null;
  #shown = '';
  #reason = '';
  #fact = h('span', { class: 'fact' });
  #sub = h('span', { class: 'sub', hidden: true });
  #end = h('span', { class: 'pocket' });
  #arrow = h('span', { class: 'go' }, h('ak-icon', { name: 'down' }));
  #body = h('div', { class: 'unfolded', hidden: true });
  #head;
  #make;

  /** `ontoggle(fold)` runs before it opens or after it closed by a press. */
  constructor(title, make, ontoggle) {
    this.#make = make;
    fill(this.#end, this.#arrow);
    this.#head = h('button', { class: 'row', type: 'button', 'aria-expanded': 'false', onclick: () => ontoggle(this) },
      h('span', { class: 'grow' }, h('span', { class: 'title' }, title, ' ', this.#fact), this.#sub), this.#end);
    this.el = h('div', {}, this.#head, this.#body);
  }

  get isOpen() { return !!this.#inside; }

  setOpen(on, state) {
    if (on === this.isOpen) return;
    this.#inside = on ? this.#make() : null;
    this.#head.setAttribute('aria-expanded', String(on));
    this.#body.hidden = !on;
    fill(this.#body, on && comeIn(h('div', {}, this.#inside.el)));
    this.#paintReason();
    if (on) this.#inside.update?.(state);
  }

  /** `fact`: what is worth knowing at a glance. `reason`: only when something is not well. */
  show({ fact = '', reason = '', state = null }) {
    setText(this.#fact, fact);
    this.#reason = reason;
    this.#paintReason();
    const key = state ? `${state.tone} ${state.text}` : '';
    if (key === this.#shown) return;
    this.#shown = key;
    fill(this.#end, state && badge(state), this.#arrow);
  }

  update(state) {
    this.#inside?.update?.(state);
  }

  #paintReason() {
    const text = this.#inside?.saysWhy ? '' : this.#reason;
    setText(this.#sub, text);
    this.#sub.hidden = !text;
  }
}

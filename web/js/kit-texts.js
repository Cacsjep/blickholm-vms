// The kit names its own icon buttons in English and has no way to give it other words. This gives
// those buttons their name in the language of the reader, also when the kit names them again.
import { t } from './lang.js';

const KEYS = new Map([
  ['Clear', 'kit.clear'],
  ['Close', 'kit.close'],
  ['Show the password', 'kit.show_password'],
]);

const known = new WeakMap();

function name(button) {
  const label = button.getAttribute('aria-label');
  if (KEYS.has(label)) known.set(button, KEYS.get(label));
  const key = known.get(button);
  if (key && label !== t(key)) button.setAttribute('aria-label', t(key));
}

/** Names every button of the kit again: after the language changed. */
export function nameKitButtons() {
  document.querySelectorAll('button[aria-label]').forEach(name);
}

export function watchKitButtons() {
  const seen = new MutationObserver((changes) => {
    for (const { type, target, addedNodes } of changes) {
      if (type === 'attributes') {
        if (target.matches('button')) name(target);
        continue;
      }
      for (const node of addedNodes) {
        if (!(node instanceof Element)) continue;
        if (node.matches('button[aria-label]')) name(node);
        node.querySelectorAll('button[aria-label]').forEach(name);
      }
    }
  });
  seen.observe(document.body, { subtree: true, childList: true, attributeFilter: ['aria-label'] });
}

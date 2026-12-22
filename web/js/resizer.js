// Two neighbouring panels whose gap can be dragged: the kit's `ak-split`, with limits that are lengths.
// The kit counts in percent of both, so what the limits are in percent is worked out for every size of the window.
import '../kit/elements/show.js';
import { h } from './dom.js';

/** The kit takes this off the first panel, for half of its bar. */
const HALF_BAR = 5;

/**
 * `name`: what is resized, in the language of the reader. `store`: under which name the browser keeps
 * the size. `stacked`: the panels lie one below the other. All sizes are numbers of `--row`: `least` and `most` of the first panel, `usual` is the
 * one a double click brings back, and `rest` always stays for the second panel. `start`: "least" or
 * "most" begins there and keeps nothing (for the gallery).
 */
export function resizable(first, second, { name, store, least, usual, most, rest, start, stacked = false }) {
  const row = parseFloat(getComputedStyle(document.body).getPropertyValue('--row'));
  const share = (rows, of) => ((rows * row + HALF_BAR) / of) * 100;
  const value = { least: 0, most: 100 }[start] ?? share(usual, stacked ? innerHeight : innerWidth);
  const el = h('ak-split', { label: name, value: value.toFixed(1), store: start ? null : store, orientation: stacked && 'vertical' }, first, second);
  new ResizeObserver(() => {
    const size = stacked ? el.clientHeight : el.clientWidth;
    if (!size) return;
    el.setAttribute('min', share(least, size).toFixed(1));
    el.setAttribute('max', Math.min(share(most, size), 100 - share(rest, size)).toFixed(1));
  }).observe(el);
  return el;
}

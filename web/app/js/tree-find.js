// Finding nodes by what is typed. It works on the data of the tree and touches no element.
import { kindOf, keyOf } from './nodes/registry.js';

/** Every node in the order of the tree: `{ node, key, level, parent, text }`. `parent`: its place in
 *  the list, or -1. */
export function listAll(state, root) {
  const all = [];
  const add = (node, level, parent) => {
    const kind = kindOf(node);
    // A line break is in no search, so nothing is found across two texts.
    all.push({ node, key: keyOf(node), level, parent, text: kind.foundBy(state, node).join('\n').toLowerCase() });
    const at = all.length - 1;
    for (const child of kind.children(state, node)) add(child, level + 1, at);
  };
  add(root, 1, -1);
  return all;
}

export const plain = (term) => term.trim().toLowerCase();

/**
 * The nodes that `term` (made `plain`) is found in, and the nodes above them, in the order of the
 * tree: entries of `all` with `match` and `holds` (a shown node lies under it).
 */
export function find(all, term) {
  const matches = new Set();
  const above = new Set();
  all.forEach((one, at) => {
    if (!one.text.includes(term)) return;
    matches.add(at);
    for (let up = one.parent; up >= 0 && !above.has(up); up = all[up].parent) above.add(up);
  });
  return all.map((one, at) => ({ ...one, match: matches.has(at), holds: above.has(at) })).filter((one) => one.match || one.holds);
}

/** `label` in pieces, `[text, found]`, so that what was typed can be marked in it. */
export function pieces(label, term) {
  const at = term ? label.toLowerCase().indexOf(term) : -1;
  if (at < 0) return [[label, false]];
  const end = at + term.length;
  return [[label.slice(0, at), false], [label.slice(at, end), true], [label.slice(end), false]].filter(([text]) => text);
}

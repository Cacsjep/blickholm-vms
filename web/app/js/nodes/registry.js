// What the tree is made of. A kind of node says here how it looks, what lies under it and what its
// view is; the shell and the tree know none of them by name.

/**
 * A node is `{ kind, id }`; the one node of a kind needs no `id`.
 *
 * A kind declares, each a function of `(state, node)` with the `state` of the store:
 * - `label`: its name in the tree and as the title of its view
 * - `icon`: a name of `web/js/icons.js` or of the kit's icons
 * - `children`: the nodes under it, optional
 * - `foundBy`: the texts the search of the tree looks in, as a list; without it, its label. A kind
 *   with an address or a model names it here, and the tree needs no change
 * - `state`: how it is, `{ text, tone }` or null, optional. The icon takes the colour of `tone` (on,
 *   warn, bad), the tooltip says `text`, a short sentence with the cause when there is one
 * - `detail(app, node)`: its view: `{ el, actions, update(state), stop() }`. `actions` (optional)
 *   lies in the notch at the foot; `update` and `stop` are optional too.
 */
const kinds = new Map();

export function defineNode(kind, declared) {
  const foundBy = (state, node) => [declared.label(state, node)];
  kinds.set(kind, { children: () => [], state: () => null, foundBy, ...declared });
}

export const kindOf = (node) => kinds.get(node.kind);

/** The name of a node in the address and in the tree. */
export const keyOf = ({ kind, id }) => (id ? `${kind}/${encodeURIComponent(id)}` : kind);

/** The way from `root` down to the node of `key`, both included, or null when there is none. */
export function pathTo(state, root, key) {
  if (keyOf(root) === key) return [root];
  for (const child of kindOf(root).children(state, root)) {
    const rest = pathTo(state, child, key);
    if (rest) return [root, ...rest];
  }
  return null;
}

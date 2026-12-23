// What the tree is made of. A kind of node says here how it looks, what lies under it and what its
// view is; the shell and the tree know none of them by name.

/**
 * A node is `{ kind, id }`; the one node of a kind needs no `id`.
 *
 * A kind declares, each a function of `(state, node)` with the `state` of the store:
 * - `label`: its name in the tree and as the title of its view
 * - `icon`: a name of `web/js/icons.js` or of the kit's icons
 * - `children`: the nodes under it, optional
 * - `isLazy` (no function): they are read when it is opened, so it is closed at first, and `state.things` keeps
 *   them up to date while it is open
 * - `seen(state, node)` runs when its line is drawn, and `press(state, node)` in place of opening its view
 * - `foundBy`: the texts the search of the tree looks in, as a list; without it, its label. A kind
 *   with an address or a model names it here, and the tree needs no change
 * - `state`: how it is, `{ text, tone }` or null, optional. The icon takes the colour of `tone` (on,
 *   warn, bad), the tooltip says `text`, a short sentence with the cause when there is one
 * - `detail(app, node)`: its view: `{ el, actions, full, hasHead, update(state), stop() }`, all but `el`
 *   optional. With `full` it takes the whole surface instead of a column in it. `actions` lies in the notch at the
 *   foot. With `hasHead` it begins with the strip of `views/detail.js`, which has the name and the actions; the
 *   shell shows the way to the node in place of its title then
 */
const kinds = new Map();

export function defineNode(kind, declared) {
  const foundBy = (state, node) => [declared.label(state, node)];
  kinds.set(kind, { children: () => [], state: () => null, foundBy, ...declared });
}

export const kindOf = (node) => kinds.get(node.kind);

/** The name of a node in the address and in the tree. */
export const keyOf = ({ kind, id }) => (id ? `${kind}/${encodeURIComponent(id)}` : kind);

/** The node of a key. */
export function nodeOf(key) {
  const [kind, id] = key.split('/');
  return id ? { kind, id: decoded(id) } : { kind };
}

/** What stands in the address was perhaps typed. */
function decoded(text) {
  try { return decodeURIComponent(text); } catch { return text; }
}

/** The way from `root` down to the node of `key`, both included, or null when there is none. */
export function pathTo(state, root, key) {
  if (keyOf(root) === key) return [root];
  for (const child of kindOf(root).children(state, root)) {
    const rest = pathTo(state, child, key);
    if (rest) return [root, ...rest];
  }
  return null;
}

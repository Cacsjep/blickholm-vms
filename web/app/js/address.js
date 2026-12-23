// What stands in the address: `#/<key of a node>`, behind it the tab of its view when that is not the first one, and
// behind that the one thing that is open there.

/** `{ key, tab, item }`, each empty when it is not named. */
export function where() {
  const [kind, id, tab = '', item = ''] = location.hash.replace(/^#\/?/, '').split('/');
  return { key: id ? `${kind}/${id}` : kind, tab, item };
}

/** Puts a tab into the address, so that a reload and a link lead to it. It is no step to go back to. */
export function keepTab(tab, item = '') {
  const { key } = where();
  history.replaceState(history.state, '', `#/${[key, tab, item].filter(Boolean).join('/')}`);
}

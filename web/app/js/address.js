// What stands in the address: `#/<key of a node>`, and behind it the tab of its view when that is not the first one.

/** `{ key, tab }`, both empty when nothing is named. */
export function where() {
  const [kind, id, tab = ''] = location.hash.replace(/^#\/?/, '').split('/');
  return { key: id ? `${kind}/${id}` : kind, tab };
}

/** Puts a tab into the address, so that a reload and a link lead to it. It is no step to go back to. */
export function keepTab(tab) {
  const { key } = where();
  history.replaceState(history.state, '', `#/${key}${tab ? `/${tab}` : ''}`);
}

// A recording server as a strip: what it is, its state, and what can be decided.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { badge, pill, sign } from '../../../js/ui.js';
import { placeOf, ROLE_ICONS, stateBadge } from '../servers.js';
import { keyOf } from '../nodes/registry.js';

/** Why an action failed, or an empty text. That it worked is seen by the state. */
export function problemText(entry) {
  return entry?.stage === 'failed' ? errorText(entry.problem) : '';
}

/** `onpick(on)`: makes the strip one of several that can be chosen. */
export function serverRow(app, id, { onpick } = {}) {
  let server = null;
  let drawn = null;
  const name = h('a', { class: 'title', href: `#/${keyOf({ kind: 'server', id })}` });
  const about = h('span', { class: 'sub' });
  const said = h('span', { class: 'sub bad', 'aria-live': 'polite' });
  const end = h('span', { class: 'pocket' });
  const tick = onpick && h('ak-check', { onchange: (e) => onpick(e.detail) });
  const kind = h('span', { class: 'go' });
  const el = h('div', { class: 'row server', role: 'listitem' }, h('span', { class: 'cut start' }, tick, kind),
    h('span', { class: 'grow' }, name, about, said), end);

  function paintEnd(entry) {
    if (entry?.stage === 'doing') {
      fill(end, h('ak-spinner', { label: t(`${entry.action}.doing`) }));
      return;
    }
    const more = h('ak-menu', { class: 'tiny', label: t('server.more', { name: server.name }), align: 'end' },
      server.state !== 'rejected' && h('option', { value: 'server.refuse' }, `${t('action.server.refuse.label')}…`),
      h('option', { value: 'server.remove', danger: true }, `${t('action.server.remove.label')}…`));
    more.addEventListener('select', (e) => app.acts.run(e.detail, [server]));
    fill(end, badge(stateBadge(server.state)), server.state !== 'accepted' && pill(t('action.server.accept.label'), () => app.acts.run('server.accept', [server])), more);
  }

  return {
    el,
    update(now, { picked = false } = {}) {
      server = now;
      const entry = app.acts.of(id);
      setText(name, server.name);
      if (kind.dataset.role !== server.role) fill(kind, sign(ROLE_ICONS[server.role]));
      kind.dataset.role = server.role;
      setText(about, placeOf(server).host);
      setText(said, problemText(entry));
      said.hidden = !said.textContent;
      if (tick) {
        tick.setAttribute('label', t('servers.pick', { name: server.name }));
        if (tick.checked !== picked) tick.checked = picked;
      }
      // The buttons stay the same ones while nothing about them changed, also under the pointer.
      const next = `${server.name} ${server.state} ${entry?.stage} ${entry?.action}`;
      if (next === drawn) return;
      drawn = next;
      paintEnd(entry);
    },
  };
}

/** Keeps the strips of `servers` in `list`, each the same element as long as it is there. */
export function rowList(list, make) {
  const rows = new Map();
  return (servers, options = () => ({})) => {
    const ids = new Set(servers.map((server) => server.id));
    for (const [id, row] of rows) {
      if (ids.has(id)) continue;
      row.el.remove();
      rows.delete(id);
    }
    servers.forEach((server, at) => {
      if (!rows.has(server.id)) rows.set(server.id, make(server.id));
      const row = rows.get(server.id);
      if (list.children[at] !== row.el) list.insertBefore(row.el, list.children[at] ?? null);
      row.update(server, options(server));
    });
  };
}

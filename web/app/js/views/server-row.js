// A recording server as a strip: what it is, its fingerprint, its state, and what can be decided.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { decide } from '../decide.js';
import { badge, pill } from '../parts.js';
import { stateBadge } from '../servers.js';
import { keyOf } from '../nodes/registry.js';

/** The fingerprint in groups of four bytes. */
function print(text) {
  const bytes = text.replaceAll(':', '').match(/../g) ?? [];
  const groups = [];
  for (let at = 0; at < bytes.length; at += 4) groups.push(h('span', {}, bytes.slice(at, at + 4).join(':')));
  return groups;
}

/** What an entry of the decisions says to the reader, or an empty text. */
export function decisionText(entry) {
  if (entry?.stage === 'failed') return errorText(entry.problem);
  return entry?.stage === 'done' ? t(`server.${entry.action}.done`) : '';
}

/** `onpick(on)`: makes the strip one of several that can be chosen. */
export function serverRow(app, id, { onpick } = {}) {
  let server = null;
  let drawn = null;
  const name = h('a', { class: 'title', href: `#/system/${keyOf({ kind: 'server', id })}` });
  const about = h('span', { class: 'sub' });
  const mark = h('span', { class: 'sub mono prints' });
  const said = h('span', { class: 'sub', 'aria-live': 'polite' });
  const end = h('span', { class: 'pocket' });
  const tick = onpick && h('ak-check', { onchange: (e) => onpick(e.detail) });
  const el = h('div', { class: 'row server', role: 'listitem' }, tick && h('span', { class: 'cut start' }, tick),
    h('span', { class: 'grow' }, name, about, mark, said), end);

  function paintEnd(entry) {
    const busy = ['queued', 'doing'].includes(entry?.stage);
    if (busy) {
      fill(end, entry.stage === 'queued' ? badge({ text: t('server.queued'), tone: '' }) : h('ak-spinner', { label: t(`server.${entry.action}.doing`) }));
      return;
    }
    const more = h('ak-menu', { class: 'tiny', label: t('server.more', { name: server.name }), align: 'end' },
      server.state !== 'rejected' && h('option', { value: 'refuse' }, `${t('server.refuse')}…`),
      h('option', { value: 'remove', danger: true }, `${t('server.remove')}…`));
    more.addEventListener('select', (e) => decide(app, server, e.detail));
    fill(end, badge(stateBadge(server.state)), server.state !== 'accepted' && pill(t('server.accept'), () => decide(app, server, 'accept')), more);
  }

  return {
    el,
    update(now, { picked = false } = {}) {
      server = now;
      const entry = app.decisions.of(id);
      setText(name, server.name);
      setText(about, `${t(`server.role.${server.role}`)}, ${t('server.version', { version: server.version })}, ${server.address}`);
      if (mark.dataset.of !== server.fingerprint) {
        mark.dataset.of = server.fingerprint;
        fill(mark, print(server.fingerprint));
      }
      setText(said, decisionText(entry));
      said.hidden = !said.textContent;
      said.classList.toggle('bad', entry?.stage === 'failed');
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

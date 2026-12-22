// The system or a site at a glance: how many servers in which state, and what needs somebody.
import { h, setText } from '../../../js/dom.js';
import { count, errorText, number, t } from '../../../js/lang.js';
import { badge, banner, caption, pill, pocket, sign } from '../../../js/ui.js';
import { byNeed, ofRole, ROLE_ICONS, waiting } from '../servers.js';
import { partsList } from './parts-list.js';
import { rowList, serverRow } from './server-row.js';

/** So many waiting servers of a role are shown here; the others are in its list. */
const HERE = 5;
const GROUPS = { active: 'recording/local', failover: 'failover/local' };

export function overview(app) {
  const tiles = h('ak-tiles', { label: t('overview.servers') });
  const unread = h('div', { class: 'notes' });
  const parts = partsList();
  const calm = h('div', { class: 'row' }, h('span', { class: 'grow' }, t('overview.calm')), badge({ text: t('part.state.ok'), tone: 'on' }));
  const queues = Object.keys(GROUPS).map((role) => queue(app, role));
  let figures = null;
  let failed = null;

  return {
    el: h('div', {}, unread, caption(t('overview.servers')), tiles, caption(t('overview.needs')),
      h('div', { class: 'group' }, calm, parts.el), queues.map((one) => one.el)),
    update({ system }) {
      const { servers, servers_error: problem } = system;
      const text = problem ? errorText(problem) : '';
      if (text !== failed) unread.replaceChildren(...(text ? [banner('bad', text)] : []));
      failed = text;
      const next = JSON.stringify(numbers(servers, problem));
      if (next !== figures) {
        tiles.items = numbers(servers, problem);
        // The kit's tiles have no place for an icon, so it is put before their label.
        const labels = tiles.querySelectorAll('.ak-tl');
        Object.values(ROLE_ICONS).forEach((name, at) => labels[at]?.prepend(sign(name)));
      }
      figures = next;
      // A failed database is the reason above already, so the part is named only once.
      const bad = system.management.parts.filter((part) => part.state !== 'ok' && part.why?.code !== problem?.code);
      parts.update(bad);
      parts.el.hidden = !bad.length;
      for (const one of queues) one.update(servers);
      calm.hidden = bad.length > 0 || !!problem || queues.some((one) => !one.el.hidden);
    },
    stop: () => app.decisions?.settle(),
  };
}

function numbers(servers, problem) {
  const shown = (list) => (problem ? '?' : number(list.length));
  const inState = (state) => servers.filter((server) => server.state === state);
  const pending = inState('pending');
  return [
    { label: t('servers.active'), value: shown(ofRole(servers, 'active')) },
    { label: t('servers.failover'), value: shown(ofRole(servers, 'failover')) },
    { label: t('overview.accepted'), value: shown(inState('accepted')) },
    { label: t('overview.waiting'), value: shown(pending), kind: pending.length ? 'warn' : '' },
    { label: t('overview.refused'), value: shown(inState('rejected')) },
  ];
}

/** The servers of a role that wait to be accepted, with the decision in place. */
function queue(app, role) {
  const title = h('span', { class: 'title' });
  const list = h('div', { class: 'group', role: 'list' });
  const show = rowList(list, (id) => serverRow(app, id));
  const el = h('div', { class: 'queue', hidden: true },
    h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, title), pocket(pill(t('overview.all'), () => app.go(GROUPS[role]))))), list);
  return {
    el,
    update(servers) {
      const all = ofRole(servers, role);
      const n = waiting(all).length;
      // One that was just decided on stays until the reader leaves, so its result can be read.
      const here = all.filter((server) => server.state === 'pending' || app.decisions.of(server.id)?.from === 'pending');
      setText(title, count(`overview.wait.${role}`, n));
      show(here.sort((a, b) => byNeed({ ...a, state: 'pending' }, { ...b, state: 'pending' })).slice(0, HERE));
      el.hidden = !here.length;
    },
  };
}

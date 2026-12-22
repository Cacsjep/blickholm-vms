// One recording server or failover server: what it registered with, its state and what can be decided.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { badge, banner, caption, group, pill, value } from '../../../js/ui.js';
import { findServer, hasDevices, placeOf, stateBadge } from '../servers.js';
import { addCamera } from '../adding/wizard.js';
import { serverStorages } from './storages.js';
import { problemText } from './server-row.js';

const FACTS = ['name', 'role', 'address', 'port', 'version'];
const GROUPS = { active: 'recording/local', failover: 'failover/local' };

export function serverView(app, { id }) {
  let server = null;
  let drawn = null;
  const { acts } = app;
  const facts = FACTS.map((key) => ({ key, el: value('') }));
  const state = h('span', { class: 'pocket' });
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const accept = pill(t('action.server.accept.label'), () => acts.run('server.accept', [server]), { kind: 'primary' });
  const refuse = pill(`${t('action.server.refuse.label')}…`, () => acts.run('server.refuse', [server]));
  const add = pill(`${t('action.device.add.label')}…`, () => addCamera(app, server), { kind: 'primary' });
  /** The storages are asked for once the server belongs to the system. */
  let storages = null;
  const room = h('div');
  const remove = pill(`${t('action.server.remove.label')}…`, async () => {
    const { role } = server;
    const key = location.hash;
    // Whoever went elsewhere in the meantime stays there.
    if (await acts.run('server.remove', [server]) && location.hash === key) app.go(GROUPS[role]);
  });

  function paint(entry) {
    const busy = acts.isBusy(id);
    fill(state, busy ? h('ak-spinner', { label: t(`${entry.action}.doing`) }) : badge(stateBadge(server.state)));
    accept.hidden = server.state === 'accepted';
    add.hidden = !hasDevices(server);
    refuse.hidden = server.state === 'rejected';
    for (const button of [accept, refuse, remove]) button.disabled = busy;
    fill(said, entry?.stage === 'failed' && banner('bad', problemText(entry)));
  }

  return {
    el: h('div', {},
      caption(t('view.parts')),
      h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('server.registration'))), state)),
      said,
      caption(t('server.data')),
      group(facts.map(({ key, el }) => h('div', { class: 'row' }, h('span', { class: 'grow' }, t(`fact.${key}`)), el))), room),
    actions: h('div', {}, remove, refuse, accept, add),
    update(now) {
      server = findServer(now, id);
      const { host, port } = placeOf(server);
      const texts = { ...server, address: host, port, role: t(`server.role.${server.role}`) };
      for (const { key, el } of facts) setText(el, texts[key]);
      if (hasDevices(server) !== !!storages) {
        storages?.stop();
        storages = hasDevices(server) ? serverStorages(app, id) : null;
        fill(room, storages?.el);
      }
      const entry = acts.of(id);
      const next = `${server.state} ${entry?.stage} ${entry?.action} ${entry?.problem?.code}`;
      if (next === drawn) return;
      drawn = next;
      paint(entry);
    },
    stop() {
      storages?.stop();
      acts.settle();
    },
  };
}

// One recording server or failover server: what it registered with, its state, what can be decided, and its storages.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { banner, pill } from '../../../js/ui.js';
import { where } from '../address.js';
import { findServer, hasDevices, placeOf, ROLE_ICONS, stateBadge } from '../servers.js';
import { addCamera } from '../adding/wizard.js';
import { headStrip } from './detail.js';
import { serverStorages } from './storages.js';
import { problemText } from './server-row.js';

const GROUPS = { active: 'recording/local', failover: 'failover/local' };

export function serverView(app, { id }) {
  let server = null;
  let said = '';
  const { acts } = app;
  const notes = h('div', { class: 'notes', 'aria-live': 'polite' });
  const accept = pill(t('action.server.accept.label'), () => acts.run('server.accept', [server]), { kind: 'primary' });
  const refuse = pill(`${t('action.server.refuse.label')}…`, () => acts.run('server.refuse', [server]));
  const add = pill(`${t('action.device.add.label')}…`, () => addCamera(app, server), { kind: 'primary' });
  const remove = pill(`${t('action.server.remove.label')}…`, async () => {
    const { role } = server;
    const { key } = where();
    // Whoever went elsewhere in the meantime stays there.
    if (await acts.run('server.remove', [server]) && where().key === key) app.go(GROUPS[role]);
  });
  const head = headStrip(remove, refuse, accept, add);
  /** The storages are asked for once the server belongs to the system. */
  let storages = null;
  const room = h('div');

  function paint(entry) {
    const isBusy = acts.isBusy(id);
    const { host, port } = placeOf(server);
    head.update({
      icon: ROLE_ICONS[server.role], name: server.name, kind: t(`server.role.${server.role}`),
      state: stateBadge(server.state), doing: isBusy ? t(`${entry.action}.doing`) : '',
      facts: [[t('fact.role'), t(`server.role.${server.role}`)], [t('fact.address'), host], [t('fact.port'), port], [t('fact.version'), server.version]],
    });
    accept.hidden = server.state === 'accepted';
    add.hidden = !hasDevices(server);
    refuse.hidden = server.state === 'rejected';
    for (const button of [accept, refuse, remove]) button.disabled = isBusy;
    const problem = problemText(entry);
    if (problem !== said) fill(notes, problem && banner('bad', problem));
    said = problem;
  }

  return {
    hasHead: true,
    el: h('div', {}, head.el, notes, room),
    update(now) {
      server = findServer(now, id);
      if (hasDevices(server) !== !!storages) {
        storages?.stop();
        storages = hasDevices(server) ? serverStorages(app, id) : null;
        fill(room, storages?.el);
      }
      paint(acts.of(id));
    },
    stop() {
      storages?.stop();
      acts.settle();
    },
  };
}

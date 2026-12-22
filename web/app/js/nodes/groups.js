// The recording servers and the failover servers of a site, each a group with its list.
import { count, errorText, t } from '../../../js/lang.js';
import { byNeed, ofRole, ROLE_ICONS, waiting } from '../servers.js';
import { serversView } from '../views/servers.js';
import { defineNode } from './registry.js';

/** The most urgent state in the group: who waits needs somebody, who was refused was decided on. */
function stateOf({ system }, role) {
  if (system.servers_error) return { text: t('tree.state.cause', { state: t('state.problem'), cause: errorText(system.servers_error) }), tone: 'bad' };
  const servers = ofRole(system.servers, role);
  const wait = waiting(servers).length;
  if (wait) return { text: count(`overview.wait.${role}`, wait), tone: 'warn' };
  const refused = servers.filter((server) => server.state === 'rejected').length;
  if (refused) return { text: count(`tree.refused.${role}`, refused), tone: 'bad' };
  return servers.length ? { text: t('tree.state.all_accepted'), tone: 'on' } : null;
}

for (const [kind, role] of [['recording', 'active'], ['failover', 'failover']]) {
  defineNode(kind, {
    label: () => t(`servers.${role}`),
    icon: () => ROLE_ICONS[role],
    children: ({ system }) => ofRole(system.servers, role).sort(byNeed).map(({ id }) => ({ kind: 'server', id })),
    state: (state) => stateOf(state, role),
    detail: (app) => serversView(app, role),
  });
}

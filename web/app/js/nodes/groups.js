// The recording servers and the failover servers of a site, each a group with its list.
import { count, t } from '../../../js/lang.js';
import { byNeed, ofRole, waiting } from '../servers.js';
import { serversView } from '../views/servers.js';
import { defineNode } from './registry.js';

for (const [kind, role, icon] of [['recording', 'active', 'camera'], ['failover', 'failover', 'refresh']]) {
  defineNode(kind, {
    label: () => t(`servers.${role}`),
    icon: () => icon,
    children: ({ system }) => ofRole(system.servers, role).sort(byNeed).map(({ id }) => ({ kind: 'server', id })),
    badge({ system }) {
      if (system.servers_error) return { text: t('state.problem'), tone: 'bad' };
      const n = waiting(ofRole(system.servers, role)).length;
      return n ? { text: count('servers.waiting', n), tone: 'warn' } : null;
    },
    detail: (app) => serversView(app, role),
  });
}

// One recording server or failover server. The devices are under the recording server they are assigned to.
import { t } from '../../../js/lang.js';
import { findServer, hasDevices, placeOf, ROLE_ICONS, stateBadge } from '../servers.js';
import { serverView } from '../views/server.js';
import { defineNode } from './registry.js';
import { withRest } from './rest.js';

defineNode('server', {
  isLazy: true,
  label: (state, { id }) => findServer(state, id).name,
  icon: (state, { id }) => ROLE_ICONS[findServer(state, id).role],
  foundBy(state, { id }) {
    const server = findServer(state, id);
    return [server.name, placeOf(server).host];
  },
  children(state, node) {
    if (!hasDevices(findServer(state, node.id))) return [];
    return withRest(state.things, node, state.things.devicesOf(node.id).map(({ id }) => ({ kind: 'device', id })));
  },
  state(all, { id }) {
    const { state } = findServer(all, id);
    return { text: t(`tree.state.${state}`), tone: stateBadge(state).tone };
  },
  detail: serverView,
});

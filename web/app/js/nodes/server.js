// One recording server or failover server.
import { t } from '../../../js/lang.js';
import { findServer, placeOf, ROLE_ICONS, stateBadge } from '../servers.js';
import { serverView } from '../views/server.js';
import { defineNode } from './registry.js';

defineNode('server', {
  label: (state, { id }) => findServer(state, id).name,
  icon: (state, { id }) => ROLE_ICONS[findServer(state, id).role],
  foundBy(state, { id }) {
    const server = findServer(state, id);
    return [server.name, placeOf(server).host];
  },
  state(all, { id }) {
    const { state } = findServer(all, id);
    return { text: t(`tree.state.${state}`), tone: stateBadge(state).tone };
  },
  detail: serverView,
});

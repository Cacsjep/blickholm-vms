// One recording server or failover server.
import { findServer, stateBadge } from '../servers.js';
import { serverView } from '../views/server.js';
import { defineNode } from './registry.js';

defineNode('server', {
  label: (state, { id }) => findServer(state, id).name,
  icon: (state, { id }) => (findServer(state, id).role === 'failover' ? 'refresh' : 'camera'),
  badge: (state, { id }) => stateBadge(findServer(state, id).state),
  detail: serverView,
});

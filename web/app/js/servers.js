// What the registrations of recording servers mean for the reader: plain functions, no page.
import { language, t } from '../../js/lang.js';
import { overall } from './parts.js';

const TONES = { pending: 'warn', accepted: 'on', rejected: 'bad' };

export const STATES = Object.keys(TONES);

export const stateBadge = (state) => ({ text: t(`server.state.${state}`), tone: TONES[state] ?? '' });

export const findServer = ({ system }, id) => system.servers.find((server) => server.id === id);

/** A new list, so it may be sorted. */
export const ofRole = (servers, role) => servers.filter((server) => server.role === role);

export const waiting = (servers) => servers.filter((server) => server.state === 'pending');

const byText = (field) => (a, b) => a[field].localeCompare(b[field], language(), { numeric: true });
const byName = byText('name');

/** Who waits for somebody comes first. */
export const byNeed = (a, b) => (b.state === 'pending') - (a.state === 'pending') || byName(a, b);

const ORDERS = {
  need: byNeed,
  name: byName,
  address: byText('address'),
  version: (a, b) => byText('version')(a, b) || byName(a, b),
};

export const SORTS = Object.keys(ORDERS);

/**
 * The servers a list shows. `before(id)`: the state in which the list still counts a server that
 * was just decided on, so that it stays in its place under the pointer.
 */
export function select(servers, { term, state, sort }, before) {
  const words = term.toLowerCase().split(/\s+/).filter(Boolean);
  const listed = (server) => ({ server, id: server.id, name: server.name, address: server.address, version: server.version, state: before(server.id) ?? server.state });
  const fits = (one) => {
    const text = `${one.name} ${one.address} ${one.version} ${one.server.fingerprint}`.toLowerCase();
    return (!state || one.state === state) && words.every((word) => text.includes(word) || one.server.fingerprint.includes(word.replaceAll(':', '')));
  };
  return servers.map(listed).filter(fits).sort(ORDERS[sort]).map((one) => one.server);
}

/** The parts of a service as one badge. */
export const overallBadge = (parts) => overall({ state: { status: { parts } } });

/** The address a recording server has to be given: that of this page, unless it only counts here. */
export function addressForOthers({ system }) {
  const own = ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname);
  return `${own ? system.management.info.name : location.hostname}:${location.port || 443}`;
}

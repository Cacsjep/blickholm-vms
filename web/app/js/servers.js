// What the registrations of recording servers mean for the reader: plain functions, no page.
import { compare, t } from '../../js/lang.js';

const TONES = { pending: 'warn', accepted: 'on', rejected: 'bad' };

export const STATES = Object.keys(TONES);

/** The name of the icon of a role. */
export const ROLE_ICONS = { active: 'recording', failover: 'failover' };

export const stateBadge = (state) => ({ text: t(`server.state.${state}`), tone: TONES[state] ?? '' });

/** The servers by id, kept as long as the list is the same one: the tree asks for thousands. */
const indexes = new WeakMap();

export function findServer({ system: { servers } }, id) {
  if (!indexes.has(servers)) indexes.set(servers, new Map(servers.map((server) => [server.id, server])));
  return indexes.get(servers).get(id);
}

/** Where a server is reached, `{ host, port }`: an IPv4 address or a name, and the port apart. */
export function placeOf({ address }) {
  const [, host, port] = /^(.*):(\d+)$/.exec(address) ?? [null, address, ''];
  return { host, port };
}

/** Devices are assigned to a recording server that belongs to the system. */
export const hasDevices = ({ role, state }) => role === 'active' && state === 'accepted';

/** A new list, so it may be sorted. */
export const ofRole = (servers, role) => servers.filter((server) => server.role === role);

export const waiting = (servers) => servers.filter((server) => server.state === 'pending');

const byText = (field) => (a, b) => compare(a[field], b[field]);
export const byName = byText('name');

/** Who waits for somebody comes first. */
export const byNeed = (a, b) => (b.state === 'pending') - (a.state === 'pending') || byName(a, b);

const ORDERS = {
  need: byNeed,
  name: byName,
  address: (a, b) => compare(placeOf(a).host, placeOf(b).host) || byName(a, b),
};

export const SORTS = Object.keys(ORDERS);

/**
 * The servers a list shows. `before(id)`: the state in which the list still counts a server that
 * was just decided on, so that it stays in its place under the pointer.
 */
export function select(servers, { term, state, sort }, before) {
  const words = term.toLowerCase().split(/\s+/).filter(Boolean);
  const listed = (server) => ({ server, id: server.id, name: server.name, address: server.address, state: before(server.id) ?? server.state });
  const fits = (one) => {
    const text = `${one.name} ${placeOf(one).host}`.toLowerCase();
    return (!state || one.state === state) && words.every((word) => text.includes(word));
  };
  return servers.map(listed).filter(fits).sort(ORDERS[sort]).map((one) => one.server);
}

/** The IPv4 address and port a recording server has to be given, or null when this page was opened
 *  by a name or on the server itself and so does not know it. */
export function addressForOthers() {
  const known = /^\d{1,3}(\.\d{1,3}){3}$/.test(location.hostname) && !location.hostname.startsWith('127.');
  return known ? `${location.hostname}:${pagePort()}` : null;
}

export const pagePort = () => location.port || '443';

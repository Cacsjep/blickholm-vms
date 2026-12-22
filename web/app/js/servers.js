// What the registrations of recording servers mean for the reader: plain functions, no page.
import { language, t } from '../../js/lang.js';

const TONES = { pending: 'warn', accepted: 'on', rejected: 'bad' };

export const STATES = Object.keys(TONES);

/** The name of the icon of a role. */
export const ROLE_ICONS = { active: 'recording', failover: 'failover' };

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
    const text = `${one.name} ${one.address} ${one.version}`.toLowerCase();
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

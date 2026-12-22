// Fake documents in the shapes of the management server. The addresses are those kept for
// documentation.
import { print } from '../../tray/fake/data.js';

export const now = () => Math.floor(Date.now() / 1000);

const two = (number) => String(number).padStart(2, '0');

export const idOf = (number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;

/** Each server has its own, also when there are hundreds. */
function addressOf(number, role) {
  if (role === 'failover') return `203.0.113.${number}`;
  return number <= 230 ? `192.0.2.${number + 20}` : `198.51.100.${number - 230}`;
}

/** The first site, and in most scenes the only one. */
export const SITE = idOf(9001);

/** `role`: active or failover. `state`: pending, accepted or rejected. */
export function server(number, state, role = 'active') {
  const name = `${role === 'failover' ? 'SPARE' : 'REC'}-${two(number)}`;
  return {
    id: idOf(role === 'failover' ? number + 5000 : number),
    name,
    host_name: name.toLowerCase(),
    role,
    address: `${addressOf(number, role)}:7444`,
    version: number % 7 ? '0.1.0' : '0.0.9',
    fingerprint: print(number + (role === 'failover' ? 50 : 4)),
    state,
    site: state === 'accepted' ? SITE : null,
  };
}

/** Everything the fake server knows. A scene changes what it needs. */
export function world() {
  const well = (name) => ({ name, since: now() - 86_400 * 3, state: 'ok' });
  return {
    needsSetup: false,
    signedIn: true,
    user: { id: idOf(8001), name: 'admin', rights: ['see', 'configure', 'operate', 'manage_access'] },
    /** Set to an error when the database does not answer. */
    down: null,
    /** The first request for the system finds the session ended. */
    expires: false,
    failsOnce: new Set(),
    /** What is wrong with the media connection of a server, by its id: see media.js. */
    media: {},
    timelineFails: false,
    system: {
      management: {
        info: { kind: 'management', role: null, name: 'VMS-01', version: '0.1.0' },
        running_since: now() - 86_400 * 3,
        parts: ['certificate', 'database', 'listener'].map(well),
      },
      servers: [],
      cameras: [],
      sites: [{ id: SITE, name: 'VMS-01', parent: null }],
    },
  };
}

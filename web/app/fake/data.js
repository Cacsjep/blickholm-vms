// Fake documents in the shapes of the management server. Names and addresses are those kept for
// documentation.
import { print } from '../../tray/fake/data.js';

export const now = () => Math.floor(Date.now() / 1000);

const two = (number) => String(number).padStart(2, '0');

export const idOf = (number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;

/** `role`: active or failover. `state`: pending, accepted or rejected. */
export function server(number, state, role = 'active') {
  const name = `${role === 'failover' ? 'spare' : 'rec'}-${two(number)}.example`;
  return {
    id: idOf(role === 'failover' ? number + 5000 : number),
    name,
    role,
    address: number % 3 ? `${name}:7444` : `192.0.2.${number % 250}:7444`,
    version: number % 7 ? '0.1.0' : '0.0.9',
    fingerprint: print(number + (role === 'failover' ? 50 : 4)),
    state,
  };
}

/** Everything the fake server knows. A scene changes what it needs. */
export function world() {
  const well = (name) => ({ name, since: now() - 86_400 * 3, state: 'ok' });
  return {
    needsSetup: false,
    signedIn: true,
    user: { id: 1, name: 'admin', role: 'administrator' },
    /** Set to an error when the database does not answer. */
    down: null,
    /** The first request for the system finds the session ended. */
    expires: false,
    failsOnce: new Set(),
    system: {
      management: {
        info: { kind: 'management', role: null, name: 'vms.example', version: '0.1.0' },
        running_since: now() - 86_400 * 3,
        parts: ['certificate', 'database', 'listener'].map(well),
      },
      servers: [],
    },
  };
}

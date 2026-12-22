// Fake documents in the shapes of the service. The addresses are those kept for documentation.
const now = () => Math.floor(Date.now() / 1000);

export const print = (seed) => Array.from({ length: 64 }, (_, at) => ((at * 7 + seed * 13 + (at * seed) % 11) % 16).toString(16)).join('');
export const colons = (text) => text.match(/../g).join(':');
export const inDays = (days) => `${new Date(Date.now() + days * 86_400_000).toISOString().slice(0, 19)}Z`;
export const failure = (code, error, values = {}) => ({ code, values, error });

const ok = (name) => ({ name, since: now() - 5400, state: 'ok' });
export const working = (name, code, sentence, values = {}) => ({ name, since: now(), state: 'working', what: { code, values, sentence } });
export const failed = (name, why) => ({ name, since: now() - 95, state: 'failed', why });

/** Everything the fake service knows. A scene changes what it needs. */
export function world(kind) {
  const management = kind === 'management';
  return {
    kind,
    administrator: true,
    unreachable: false,
    /** How long the service stays away after a restart, in milliseconds. */
    away: 4000,
    info: { kind, role: management ? null : 'active', name: management ? 'vms.example' : 'rec-01.example', version: '0.1.0' },
    running_since: now() - 86_400 * 3,
    port: management ? 7443 : 7444,
    settings: {
      port: management ? 7443 : 7444,
      database: management ? { host: 'localhost', port: 5432, name: 'blickholm', user: 'blickholm', password_set: true } : null,
      role: management ? null : 'active',
    },
    listener: ok('listener'),
    database: management ? ok('database') : null,
    certificate: {
      fingerprint: print(management ? 3 : 5),
      subject: management ? 'CN=vms.example' : 'CN=rec-01.example',
      names: management ? ['vms.example', '192.0.2.10'] : ['rec-01.example', '192.0.2.21'],
      valid_from: inDays(-30),
      valid_until: inDays(3620),
      self_signed: true,
    },
    /** True on a fresh system, until the administrator is created on the web page. */
    setupNeeded: false,
    link: management ? null : link('accepted'),
    busyPorts: [8080],
  };
}

function server(number, state) {
  return {
    id: `00000000-0000-4000-8000-00000000000${number}`,
    name: `rec-0${number}.example`,
    role: 'active',
    address: `rec-0${number}.example:7444`,
    version: '0.1.0',
    fingerprint: print(number + 4),
    state,
  };
}

const STANDS = { pending: 'pending', accepted: 'accepted', refused: 'rejected', unreachable: 'accepted', other_certificate: 'accepted' };

export function link(state, address = 'vms.example:7443') {
  if (state === 'none') return { address: null, fingerprint: null, state, since: now(), registration: null, why: null };
  return {
    address,
    fingerprint: print(3),
    state,
    since: now() - 60,
    registration: STANDS[state] ? server(1, STANDS[state]) : null,
    why: why(state, address),
  };
}

function why(state, address) {
  if (state === 'refused') {
    return failure('management.refused', `The management server ${address} rejected this recording server.`, { address, name: 'rec-01.example' });
  }
  if (state === 'unreachable') {
    return failure('client.unreachable', `No connection to ${address}.`, { address, reason: 'connection refused (os error 10061)' });
  }
  if (state === 'other_certificate') {
    return failure('management.other_certificate', `${address} shows another certificate.`, { address, expected: colons(print(3)), shown: colons(print(9)) });
  }
  return null;
}

/** The parts as `GET /local/status` lists them. */
export function parts(service) {
  const list = [service.listener, ok('certificate')];
  if (Date.parse(service.certificate.valid_until) < Date.now()) {
    const until = service.certificate.valid_until;
    list[1] = failed('certificate', failure('certificate.expired', `The certificate expired on ${until}.`, { until }));
  }
  if (service.database) list.push(service.database);
  if (service.link) list.push(linkPart(service.link));
  return list.sort((a, b) => a.name.localeCompare(b.name));
}

function linkPart({ state, address, why: reason }) {
  if (state === 'none') return failed('management', failure('management.not_set', 'This recording server does not belong to a management server yet.'));
  if (state === 'contacting') return working('management', 'management.contacting', `Contacting ${address}.`, { address });
  if (state === 'pending') return working('management', 'management.waiting', `${address} waits for somebody to accept.`, { address, name: 'rec-01.example' });
  return state === 'accepted' ? ok('management') : failed('management', reason);
}

const line = (ago, level, target, text) => `${new Date(Date.now() - ago * 1000).toISOString()} ${level.padEnd(5)} ${target}  ${text}`;

export const logLines = () => [
  line(5400, 'INFO', 'bh_node::program', 'Blickholm VMS 0.1.0 starts.'),
  line(5399, 'INFO', 'bh_node::serve', 'Listening on every address of this computer.'),
  line(5398, 'DEBUG', 'bh_node::serve', 'The local channel is open.'),
  line(620, 'WARN', 'bh_node::health', 'database: The connection to the database was lost (connection reset): check that Postgres is running, then try again.'),
  line(560, 'INFO', 'bh_node::health', 'database: in order.'),
  line(95, 'ERROR', 'bh_node::routes', 'Work for a request failed: task 41 panicked.'),
  line(12, 'INFO', 'bh_node::routes::restart', 'A restart was asked for on this computer.'),
];

// The scenes of `?fake=<scene>`: how the service stands, and the strip that is open at the start
// (without one, the first that needs somebody).
import { failed, failure, inDays, link, world } from './data.js';

const management = (change = () => {}, open = undefined) => scene('management', change, open);
const recording = (change = () => {}, open = undefined) => scene('recording', change, open);

function scene(kind, change, open) {
  return {
    open,
    make() {
      const service = world(kind);
      change(service);
      return service;
    },
  };
}

const linked = (state, open) => recording((it) => { it.link = link(state); }, open);

export const SCENES = {
  'management-ok': management(),
  'management-setup-needed': management((it) => { it.setupNeeded = true; }),
  // The installer did not finish, so its repair is what helps.
  'management-no-database': management((it) => {
    it.database = failed('database', failure('database.not_set', 'No database is set.'));
  }),
  'management-database-wrong-login': management((it) => {
    it.database = failed('database', failure('database.wrong_login', 'The database refused the user "blickholm".', { user: 'blickholm' }));
  }),
  'recording-not-set': linked('none'),
  'recording-waiting': linked('pending'),
  'recording-accepted': linked('accepted', 'management'),
  'recording-refused': linked('refused'),
  'recording-unreachable': linked('unreachable'),
  'recording-other-certificate': linked('other_certificate'),
  restarting: { ...recording((it) => { it.away = 25_000; }), restarts: true },
  'restart-failed': { ...recording((it) => { it.away = Infinity; }), restarts: true },
  'not-administrator': management((it) => {
    it.administrator = false;
    it.setupNeeded = true;
  }),
  'service-unreachable': management((it) => { it.unreachable = true; }),
  'certificate-expiring': management((it) => {
    Object.assign(it.certificate, { valid_until: inDays(12), self_signed: false });
  }, 'certificate'),
  'port-in-use': management((it) => {
    it.busyPorts.push(it.port);
    it.listener = failed('listener', portInUse(it.port));
  }),
  log: management(() => {}, 'log'),
};

export function portInUse(port) {
  return failure('node.port_in_use', `The port ${port} is used by another program.`, { port: String(port) });
}

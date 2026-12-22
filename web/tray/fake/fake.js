// A service and a tray program that exist only in this page, for `?fake=<scene>`. It answers like
// the routes do and changes what it is told to change, so a whole way can be walked through.
// Try: the word "wrong" as a password, "192.0.2.99" as a host, port 8080.
import { colons, failure, link, logLines, parts, print, working } from './data.js';
import { portInUse, SCENES } from './scenes.js';

const STOPPING = 1200;
const OFF = '192.0.2.99';

const pause = (time) => new Promise((done) => { setTimeout(done, time); });
const good = (doc = null) => ({ status: doc === null ? 204 : 200, doc });
const bad = (status, code, error, values) => ({ status, doc: failure(code, error, values) });

/** The strip to `open`, whether the scene `restarts` at once, and the `transport` for api.js. */
export function fakeService(name) {
  const scene = Object.hasOwn(SCENES, name) ? SCENES[name] : SCENES['management-ok'];
  const service = scene.make();
  return {
    open: scene.open,
    restarts: !!scene.restarts,
    async transport(method, path, body) {
      await pause(150);
      const [place] = path.split('?');
      // A copy, as over the network: the page never holds what the service changes later.
      return structuredClone(await answer(service, method, place, body));
    },
  };
}

async function answer(service, method, path, body) {
  if (path.startsWith('/tray/')) return tray(service, path);
  if (isAway(service)) return bad(503, 'tray.service_unreachable', 'The service does not answer.', { cause: 'No connection to the local channel (os error 2).', cause_code: 'client.unreachable' });
  if (method !== 'GET' && !service.administrator) {
    return bad(403, 'http.administrator_needed', 'Only an administrator of this computer may do this.');
  }
  const route = ROUTES[`${method} ${path}`];
  return route ? route(service, body) : bad(404, 'http.not_found', 'There is nothing at this path.');
}

async function tray(service, path) {
  if (path === '/tray/context') return good({ service: service.kind, administrator: service.administrator, version: '0.1.0', lang: 'en', system_theme: 'dark' });
  if (path === '/tray/choose-file') {
    await pause(600);
    return good({ path: 'C:\\Certificates\\VMS-01.pfx' });
  }
  if (path === '/tray/open-log' || path === '/tray/language') return good({});
  if (path === '/tray/elevate') return bad(409, 'tray.elevation_declined', 'The question of Windows was answered with no.');
  return bad(404, 'tray.no_page_yet', 'The web page of the server does not exist yet.');
}

function isAway(service) {
  if (service.unreachable) return true;
  if (!service.restartAt) return false;
  const gone = Date.now() - service.restartAt;
  if (gone < STOPPING) return false;
  if (gone < STOPPING + service.away) return true;
  service.restartAt = null;
  service.running_since = Math.floor(Date.now() / 1000);
  service.port = service.settings.port;
  if (!service.busyPorts.includes(service.port)) service.listener = { name: 'listener', since: service.running_since, state: 'ok' };
  return false;
}

const needsRestart = (service) => service.port !== service.settings.port;

function settings(service) {
  const { address, fingerprint } = service.link ?? {};
  return good({ ...service.settings, restart_needed: needsRestart(service), management: address ? { address, fingerprint } : null });
}

const badPort = (given) => bad(400, 'settings.port_out_of_range', `${given} is not a port.`, { given: String(given) });
const isPort = (port) => Number.isInteger(port) && port > 0 && port < 65_536;

const ROUTES = {
  'GET /local/status': (it) => good({ info: it.info, running_since: it.running_since, port: it.port, restart_needed: needsRestart(it), parts: parts(it) }),
  'POST /local/restart': (it) => {
    it.restartAt = Date.now();
    return good({ restarting: true });
  },
  'GET /local/settings': settings,
  'PUT /local/settings/port': (it, { port }) => {
    if (!isPort(port)) return badPort(port);
    if (port !== it.port && it.busyPorts.includes(port)) return { status: 409, doc: portInUse(port) };
    it.settings.port = port;
    return settings(it);
  },
  'GET /local/setup': (it) => good({ needed: it.setupNeeded }),
  'GET /local/certificate': (it) => good(it.certificate),
  'POST /local/certificate': certificate,
  'GET /local/log': () => good({ folder: 'C:\\ProgramData\\Blickholm\\VMS\\log', file: 'C:\\ProgramData\\Blickholm\\VMS\\log\\blickholm.log' }),
  'GET /local/log/tail': () => good({ lines: logLines() }),
  'PUT /local/settings/database': database,
  'DELETE /local/settings/database': (it) => {
    it.settings.database = null;
    it.database = SCENES['management-no-database'].make().database;
    return settings(it);
  },
  'GET /local/management': (it) => good(it.link),
  'PUT /local/management': management,
  'DELETE /local/management': (it) => {
    it.link = link('none');
    return good(it.link);
  },
};

function certificate(service, { path, password }) {
  if (password === 'wrong') return bad(400, 'certificate.wrong_password', `The file ${path} does not open with this password.`, { path });
  if (path.endsWith('.pfx') && !password) return bad(400, 'certificate.password_needed', `The file ${path} does not open without a password.`, { path });
  if (!/\.(pfx|p12|pem)$/.test(path)) return bad(400, 'certificate.file_not_found', `The service does not find the file ${path}.`, { path });
  Object.assign(service.certificate, { fingerprint: print(12), self_signed: false });
  return good(service.certificate);
}

async function database(service, wanted) {
  await pause(900);
  if (!isPort(wanted.port)) return badPort(wanted.port);
  for (const name of ['host', 'name', 'user']) {
    if (!wanted[name]) return bad(400, 'settings.empty_value', `The database ${name} is empty: fill it in.`, { which: `database ${name}` });
  }
  const { host, port, name, user, password } = wanted;
  if (host === OFF) return bad(409, 'database.unreachable', `The database at ${host}:${port} cannot be reached.`, { host, port: String(port), reason: 'connection refused' });
  if (password === 'wrong') return bad(409, 'database.wrong_login', `The database refused the user ${user}.`, { user });
  service.settings.database = { host, port, name, user, password_set: !!password };
  service.database = working('database', 'database.migrating', `Bringing the tables of ${name} up to date.`, { host, port: String(port), name });
  setTimeout(() => { service.database = { name: 'database', since: Math.floor(Date.now() / 1000), state: 'ok' }; }, 3000);
  return settings(service);
}

async function management(service, { address, replace }) {
  if (!/^\d{1,3}(\.\d{1,3}){3}:\d+$/.test(address)) {
    return bad(400, 'settings.bad_management_address', `The address of the management server is wrong. ${address} is not an address.`, { given: address, cause: 'address.invalid' });
  }
  const now = service.link;
  if (!replace && now.address && now.address !== address) {
    return bad(409, 'management.other_address', `This recording server belongs to ${now.address} already.`, { address: now.address, wanted: address });
  }
  await pause(1500);
  if (address.startsWith(`${OFF}:`)) return bad(502, 'client.unreachable', `No connection to ${address}.`, { address, reason: 'connection refused' });
  if (!replace && now.state === 'other_certificate') {
    return bad(409, 'management.other_certificate', `${address} shows another certificate.`, { address, expected: colons(print(3)), shown: colons(print(9)) });
  }
  service.link = link('pending', address);
  return good(service.link);
}

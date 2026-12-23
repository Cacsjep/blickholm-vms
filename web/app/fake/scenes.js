// The scenes of `?fake=<scene>`: how the server stands, and what the page starts with.
import { failed, failure } from '../../tray/fake/data.js';
import { camera } from './cameras.js';
import { certificateChanged, deviceId, encryptionLost, noPicture, notices, Recording, refused, rule, sensorId, storage, streamId } from './devices.js';
import { idOf, server, SITE, world } from './data.js';

const unreachable = () => failure('database.unreachable', 'The database cannot be reached.', { host: '127.0.0.1', port: '5432', reason: 'connection refused' });

/** `change(world)` says how the server stands; `start` is what the page begins with. */
const scene = (change = () => {}, start = {}) => ({
  start,
  make() {
    const it = world();
    change(it);
    return it;
  },
});

const signedOut = (signIn, change = () => {}) => scene((it) => {
  it.signedIn = false;
  change(it);
}, { signIn });

const several = (it) => {
  it.system.servers = [server(1, 'accepted'), server(2, 'pending'), server(3, 'pending'), server(4, 'rejected'), server(5, 'pending'), server(1, 'accepted', 'failover')];
  it.failsOnce.add(idOf(3));
};

const longNames = (it) => {
  several(it);
  it.user.name = 'administrator.with.a.long.name';
  it.system.servers[1].name = 'Aufzeichnungsserver Parkhaus Nordeinfahrt, zweites Untergeschoss, Technikraum hinter der Schrankenanlage';
};

/** Eight cameras on the first server, and one for each trouble. `cells`: the numbers of those that are shown. */
const viewing = (cells, given = {}, change = () => {}) => scene((it) => {
  several(it);
  const names = ['Entrance', 'Car park, north', 'Loading ramp', 'Stairs', 'Reception', 'Server room', 'Yard', 'Gate 2', 'Never recorded', 'Roof', 'Signs in', 'Wrong password', 'H.265', 'Not allowed', 'Away', 'Slow'];
  it.system.cameras = names.map((name, at) => camera(at + 1, name, idOf(1)));
  change(it);
}, { hash: '#/viewing', viewing: { ...given, cells: cells.map((number) => number && camera(number).id) } });

/** A server with devices in every state. `change(recording)` goes on from there. */
const recording = (hash, change = () => {}, start = {}) => scene((it) => {
  several(it);
  const all = new Recording();
  it.recording = all;
  const on = idOf(1);
  all.storages.push(storage(on, 1), storage(on, 2, { name: 'Long', path: 'E:\\Archive', keep: { days: 90, limit_gb: 8000 }, is_default: false }));
  all.add(on, 1, 'Entrance');
  all.add(on, 2, 'Car park', { cameras: ['Car park, north', 'Car park, south', 'Car park, ramp', 'Car park, exit'] });
  all.add(on, 3, 'Gate', { state: { state: 'failed', step: 'sign_in', error: refused() } });
  all.add(on, 4, 'Loading ramp', { state: { state: 'applying', step: 'read_streams' }, cameras: [] });
  all.add(on, 5, 'Stairs', { is_on: false });
  all.add(on, 6, 'Yard', { state: { state: 'waiting' }, cameras: [] });
  all.add(on, 7, 'Reception', { driver: 'rtsp', settings: { path: '/live' }, seen: { open: { password: true, control: true, video: true } } });
  all.rules.push(rule(2, 'Entrance, all day', { while: 'always', cameras: { which: 'these', sensors: [sensorId(1)] } }, { days: 14, storage: 'Longest', stream: 'small' }));
  change(all, it);
}, { hash, ...start });

/** A device whose connection is not the one that is remembered. */
const untrusted = (error, change) => recording(`#/device/${deviceId(9)}`, (all, it) => {
  all.add(idOf(1), 9, 'Back door', { state: { state: 'failed', step: 'secure', error: error() } });
  change?.(it);
});

/** The page of a camera with something beside its video. What becomes of it when it is switched on stands in beside.js by its number. */
const counter = (number, parts, change, area = '') => recording(`#/sensor/${sensorId(number)}${area}`, (all) => {
  all.add(idOf(1), number, 'Counter', { parts });
  change?.(all);
});

/** The wizard as it stands at a step. */
const adding = (given, change) => recording(`#/server/${idOf(1)}`, change, { adding: { server: idOf(1), given } });

/** The step of the address, where the search was started and ends in the way that `how` names: see search.js. */
const searching = (how) => adding({ step: 'address', searches: true }, (all) => { all.search = how; });

/** Every seventh waits, every eleventh is refused. */
const stateOf = (number) => {
  if (number % 7 === 0) return 'pending';
  return number % 11 ? 'accepted' : 'rejected';
};

export const SCENES = {
  // Any step: `&step=language`, `administrator` or `summary`.
  'setup-needed': scene((it) => {
    it.needsSetup = true;
    it.signedIn = false;
  }),
  signin: signedOut({}),
  'signin-wrong': signedOut({ name: 'admin', problem: failure('session.wrong_login', 'The name or the password is wrong.') }),
  'signin-too-many': signedOut({ name: 'admin', problem: failure('session.too_many_attempts', 'Too many attempts.', { seconds: '30' }) }),
  'signin-database-down': signedOut({}, (it) => { it.down = unreachable(); }),
  'system-empty': scene(),
  'servers-empty': scene(() => {}, { hash: '#/recording/local' }),
  'system-waiting': scene(several),
  'servers-waiting': scene(several, { hash: '#/recording/local' }),
  // Accepting asks for the site.
  'servers-several-sites': scene((it) => {
    several(it);
    it.system.sites.push({ id: idOf(9002), name: 'Nord', parent: SITE }, { id: idOf(9003), name: 'Süd', parent: SITE });
  }, { hash: '#/recording/local' }),
  'system-many': scene((it) => {
    const numbers = Array.from({ length: 300 }, (_, at) => at + 1);
    it.system.servers = [...numbers.map((number) => server(number, stateOf(number))), server(1, 'accepted', 'failover'), server(2, 'pending', 'failover')];
  }, { hash: '#/recording/local' }),
  // Everything that has to give way: the name of the user, the title, the row of buttons.
  'shell-long-names': scene(longNames, { hash: `#/server/${idOf(2)}` }),
  // The side as narrow and as wide as it can be dragged.
  'shell-side-smallest': scene(longNames, { hash: `#/server/${idOf(2)}`, side: 'least' }),
  'shell-side-largest': scene(longNames, { hash: `#/server/${idOf(2)}`, side: 'most' }),
  'server-detail': scene(several, { hash: `#/server/${idOf(2)}` }),
  'server-missing': scene(several, { hash: `#/server/${idOf(999)}` }),
  management: scene(several, { hash: '#/management/local' }),
  'management-problem': scene((it) => {
    const why = unreachable();
    it.system.management.parts = it.system.management.parts.map((part) => (part.name === 'database' ? failed('database', why) : part));
    it.system.servers_error = why;
  }, { hash: '#/management/local' }),
  // The viewing area: `viewing-live` and `viewing-archive` with pictures, then one for each state.
  'viewing-empty': viewing([]),
  'viewing-live': viewing([1, 2, 3, 4]),
  'viewing-live-1-5': viewing([1, 2, 3, 4, 5, 6], { layout: '1+5' }),
  'viewing-live-1-7': viewing([1, 2, 3, 4, 5, 6, 7, 8], { layout: '1+7' }),
  'viewing-live-16': viewing([1, 2, 3, null, 5, 6, 7, 8, 9, 10], { layout: '4x4' }),
  // Starting, waiting for the next try, a codec no browser has, not allowed, away with its last picture, no camera.
  'viewing-live-states': viewing([11, 12, 13, 14, 15, 17], { layout: '3x3' }),
  // Switch sound and objects on: 1 and 2 sound, 3 has a codec no browser knows, 5 fails at the server; 1 and 4 have objects, those of 6 cannot be read.
  'viewing-live-beside': viewing([1, 2, 3, 4, 5, 6], { layout: '3x3' }),
  'viewing-archive-beside': viewing([1, 2, 3, 4, 5, 6], { mode: 'archive', layout: '3x3' }),
  // Switch the marks for motion on: 1 has the cells of the recording server, 36 has none, so the browser looks itself.
  'viewing-live-motion': viewing([1, 36], {}, (it) => { it.system.cameras.push(camera(36, 'Barrier', idOf(1))); }),
  'viewing-live-connecting': viewing([1, 2], {}, (it) => { it.media[idOf(1)] = 'silent'; }),
  'viewing-live-reconnecting': viewing([1, 2], {}, (it) => { it.media[idOf(1)] = 'breaks'; }),
  'viewing-live-refused': viewing([1, 2], {}, (it) => { it.media[idOf(1)] = 'refused'; }),
  'viewing-archive': viewing([1, 2, 3, 4], { mode: 'archive' }),
  'viewing-archive-1': viewing([1], { mode: 'archive', layout: '1' }),
  'viewing-archive-16': viewing([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], { mode: 'archive', layout: '4x4' }),
  // A camera without recordings, a time before the oldest one, and a slow one.
  'viewing-archive-gap': viewing([9, 1, 16, 13], { mode: 'archive', time: Date.now() - 4 * 86_400_000 }),
  'viewing-archive-slow': viewing([16, 13, 9, 14], { mode: 'archive' }),
  'viewing-archive-no-timeline': viewing([1, 2], { mode: 'archive' }, (it) => { it.timelineFails = true; }),
  // Devices and cameras. In the tree of `recording-server` there is one in each state.
  'recording-server': recording(`#/server/${idOf(1)}`),
  'recording-server-no-storage': recording(`#/server/${idOf(1)}`, (all) => { all.storages = []; }),
  'recording-many': recording(`#/device/${deviceId(20)}`, (all) => {
    for (let number = 20; number < 1000; number += 1) all.add(idOf(1), number, `CAM-${String(number).padStart(4, '0')}`);
  }),
  // A page with tabs or areas opens at the one that its address ends with.
  device: recording(`#/device/${deviceId(1)}`),
  'device-connection': recording(`#/device/${deviceId(1)}/connection`),
  'device-notices': recording(`#/device/${deviceId(8)}`, (all) => all.add(idOf(1), 8, 'Side entrance', { notices: notices() })),
  'camera-notices': recording(`#/sensor/${sensorId(8)}/streams`, (all) => all.add(idOf(1), 8, 'Side entrance', { notices: notices() })),
  'device-refused': recording(`#/device/${deviceId(3)}`),
  'device-certificate': untrusted(certificateChanged),
  'device-certificate-lost': untrusted(encryptionLost),
  // Without the right to configure there is no button.
  'device-certificate-no-right': untrusted(certificateChanged, (it) => { it.user.rights = ['see']; }),
  'device-missing': recording(`#/device/${deviceId(999)}`),
  camera: recording(`#/sensor/${sensorId(1)}`),
  // The large one is not as usual: its codec, and two of the values that are folded away.
  'camera-streams': counter(31, ['sound', 'metadata'], (all) => {
    all.rules[0].while = 'always';
    Object.assign(all.streams.find(({ id }) => id === streamId(31, 0)), { wish: { codec: 'h265', kilobits: 4000 }, always_runs: true });
  }, `/streams/${streamId(31, 0)}`),
  'camera-streams-none': counter(37, [], (all) => { all.streams = []; }, '/streams'),
  'camera-motion': recording(`#/sensor/${sensorId(1)}/motion`),
  // The recording server has no pictures of it to look at.
  'camera-motion-by-sizes': counter(36, [], () => {}, '/motion'),
  // One of its rules names a storage that is not there.
  'camera-recording': recording(`#/sensor/${sensorId(1)}/recording`),
  'camera-connection': recording(`#/sensor/${sensorId(7)}/connection`),
  'camera-refused': recording(`#/sensor/${sensorId(3)}`),
  'camera-stream-failed': recording(`#/sensor/${sensorId(1)}/streams/${streamId(1, 0)}`, (all) => {
    all.states.set(all.streams.find((one) => one.sensor === sensorId(1)).id, { state: 'failed', step: 'first_frame', error: noPicture() });
  }),
  // Switch sound and objects on over the live picture. The first has both, and a rule that records its sound.
  'camera-sound': counter(31, ['sound', 'metadata'], (all) => { all.rules[0].record.sound = true; }),
  'camera-objects': counter(32, ['metadata']),
  // The server cannot give the sound, the browser does not know it, the objects cannot be read.
  'camera-sound-failed': counter(33, ['sound']),
  'camera-sound-codec': counter(34, ['sound']),
  'camera-objects-unreadable': counter(35, ['metadata']),
  // The camera had no session left for its metadata.
  'camera-metadata-given-up': recording(`#/sensor/${sensorId(8)}/streams/${streamId(8, 2)}`, (all) => {
    all.add(idOf(1), 8, 'Counter', { parts: ['metadata'] });
    all.givenUp.add(all.streams.at(-1).id);
  }),
  'camera-not-recorded': recording(`#/sensor/${sensorId(2)}/recording`, (all) => { all.rules = []; }),
  rules: recording('#/rules'),
  'rules-none': recording('#/rules', (all) => { all.rules = []; }),
  'adding-driver': adding({}),
  'adding-address': adding({ step: 'address' }),
  'adding-search-running': searching('running'),
  'adding-search-many': searching('many'),
  'adding-search-few': searching('few'),
  'adding-search-none': searching('none'),
  'adding-search-blocked': searching('blocked'),
  'adding-search-partly': searching('partly'),
  'adding-search-busy': searching('busy'),
  'adding-search-not-allowed': searching('not_allowed'),
  'adding-search-not-accepted': searching('not_accepted'),
  'adding-search-not-connected': searching('not_connected'),
  // The service does not offer the search to this user: there is no button.
  'adding-search-hidden': adding({ step: 'address' }, (all, it) => { it.user.rights = ['see']; }),
  'adding-login': adding({ step: 'login', address: '192.0.2.40' }),
  // Confirm it: the camera is added, and its connection is not encrypted.
  'adding-summary': adding({ step: 'summary', address: '192.0.2.40', name: 'Gate 2', login: 'viewer', password: 'a quiet green river' }),
  // Confirm it: the sign-in fails.
  'adding-refused': adding({ step: 'summary', address: '192.0.2.40', name: 'Gate 2', login: 'viewer', password: 'wrong' }),
  'session-expired': scene((it) => {
    several(it);
    it.expires = true;
  }, { hash: '#/recording/local' }),
};

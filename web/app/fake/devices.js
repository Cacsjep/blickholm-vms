// The devices, cameras, rules and storages of the fake system, in the shapes of the service.
// A new device takes its steps in some seconds. Try the password "wrong", an address that ends in .99, where nothing
// answers, or the driver RTSP, with which nothing is encrypted.
import { failure } from '../../tray/fake/data.js';
import { idOf, SITE } from './data.js';

const DEVICE = 20_000;
/** Those of the media connection (cameras.js), so that each has a picture. */
const SENSOR = 7000;
const STEPS = ['find', 'secure', 'identify', 'sign_in', 'read_device', 'read_streams'];
const STEP_LASTS = 900;

export const deviceId = (number) => idOf(DEVICE + number);
export const sensorId = (number) => idOf(SENSOR + number);

/** Of a camera with one picture: 0 and 1 are its video, then come its `parts`. */
export const streamId = (number, at) => idOf(50_000 + number * 4 + at);

export const refused = () => failure('driver.auth.wrong_password', 'The device refused the user viewer or the password.', { user: 'viewer', address: '192.0.2.99', device: 'Gate', step: 'sign_in' });
export const noPicture = () => failure('driver.timeout.first_frame', 'Large was started over UDP, but no picture came in 10 s.', { stream: 'Large', transport: 'UDP', seconds: '10', device: 'Entrance' });
const certificate = { address: '198.51.100.10', device: 'Back door', step: 'secure' };
export const certificateChanged = () => failure('driver.tls.changed', 'The device shows another certificate than the one that is remembered.', certificate);
export const encryptionLost = () => failure('driver.tls.lost', 'The device was reached over HTTPS before, and now is not.', { ...certificate, reason: 'connection refused' });
const unreachable = (address) => failure('driver.net.unreachable', `Nothing answers at ${address}.`, { address, server: 'REC-01', device: address, step: 'find' });

/** What a device tells although it works: one the page has a text for, and one of a newer service that it does not know. */
export const notices = () => [
  failure('driver.stream.profile_not_created', 'No stream of our own could be made: the device has no free profile. In use: Profile_1 as large and Profile_2 as small stream.', { reason: 'the device has no free profile', large: 'Profile_1', small: 'Profile_2', address: '198.51.100.9', device: 'Entrance' }),
  failure('camera.took_other', 'The camera took 12 instead of 13 for stream.rate of the stream Large.', { name: 'Large', setting: 'stream.rate', asked: '13', got: '12' }),
  failure('driver.setting.out_of_range', 'stream.size cannot be 960x540. Allowed: 1920x1080, 1280x720.', { setting: 'stream.size', value: '960x540', allowed: '1920x1080, 1280x720' }),
  failure('driver.setting.refused', 'The device refused stream.gop = 200.', { setting: 'stream.gop', value: '200', reason: 'invalid argument' }),
  failure('driver.not_known_here', 'The page has no text for this one, so it shows the sentence of the service.'),
];

export const storage = (server, number, given = {}) => ({
  id: idOf(30_000 + number), server, name: 'Recordings', path: 'D:\\Recordings', keep: { days: 30, limit_gb: null }, reserve_gb: 20, is_default: true, ...given,
});

const record = (given) => ({ stream: 'large', before: 10, after: 10, before_from: 'same_stream', days: null, storage: null, sound: false, metadata: true, ...given });

export const rule = (number, name, given = {}, recorded = {}) => ({
  id: idOf(40_000 + number), name, is_on: true, cameras: { which: 'any' }, but_not: [], while: 'motion', record: record(recorded), ...given,
});

/** What a camera sends beside its video. */
const OFFERS = { sound: { codec: 'g711u', sample_rate: 8000, channels: 1 }, metadata: { codec: 'onvif_metadata' } };

/** What the fake knows of recording: lists of things, and by id how each is (`{ state, step, error }`). */
export class Recording {
  devices = [];
  sensors = [];
  streams = [];
  storages = [];
  rules = [rule(1, 'Motion everywhere')];
  states = new Map();
  /** The ids of the sound and metadata streams that the camera has no session for. */
  givenUp = new Set();
  #added = new Map();
  /** Above every number of a scene. */
  #last = 5000;

  /** `cameras`: their names. `state` is that of the device; the cameras are well unless `below` says something else. */
  add(server, number, name, { state = { state: 'applied' }, below = { state: 'applied' }, cameras = [name], parts = [], ...given } = {}) {
    const id = deviceId(number);
    this.devices.push({
      id, server, name, driver: 'onvif', settings: {}, address: `198.51.100.${number % 250 + 1}`, port: null, login: 'viewer', is_on: true, notices: [],
      seen: { maker: 'Example', model: 'EX-3215', firmware: '11.8.61', serial: `EX00${number}`, mac: null, certificate: null, way: { encrypted: true, method: 'digest' }, open: { password: false, control: false, video: false } },
      ...given,
    });
    this.states.set(id, state);
    cameras.forEach((camera, at) => this.#camera(id, number + at * 1000, at + 1, camera, below, parts));
    return id;
  }

  #camera(device, number, place, name, state, parts = []) {
    const id = sensorId(number);
    this.sensors.push({ id, device, number: place, key: `video_${place}`, name, is_on: true, storage: null, uses: { live: null, live_small: null, analysis: null } });
    this.states.set(id, state);
    [['Large', { width: 1920, height: 1080 }, 25], ['Small', { width: 640, height: 360 }, 15]].forEach(([title, size, rate], at) => {
      const stream = streamId(number, at);
      this.streams.push({ id: stream, sensor: id, kind: 'video', key: `profile_${at}`, name: title, profile: at && number % 3 === 0 ? 'camera' : 'ours', wish: {}, always_runs: false, offer: { codec: at ? 'h264' : 'h265', size, rate, gop: 50 } });
      this.states.set(stream, { state: 'applied' });
    });
    parts.forEach((kind, at) => {
      const stream = streamId(number, 2 + at);
      this.streams.push({ id: stream, sensor: id, kind, key: `${kind}:0`, name: kind === 'sound' ? 'Microphone' : 'Metadata', profile: 'camera', wish: {}, always_runs: false, offer: OFFERS[kind] });
      this.states.set(stream, { state: 'applied' });
    });
  }

  /** A device that somebody added now. */
  begin(server, given) {
    this.#last += 1;
    const { driver, address, port, login, name, path } = given;
    const isOpen = driver === 'rtsp';
    const id = this.add(server, this.#last, name || address, {
      cameras: [], driver, address, port: port || null, login: login || null, settings: path ? { path } : {}, state: { state: 'waiting' },
      seen: { maker: null, model: null, firmware: null, serial: null, mac: null, certificate: null, way: null, open: { password: isOpen, control: isOpen, video: isOpen } },
    });
    this.restart(id, given.password);
    return id;
  }

  restart(id, password) {
    const before = this.#added.get(id);
    this.#added.set(id, { at: Date.now(), password: password ?? before?.password, number: before?.number ?? this.#last });
  }

  stateOf(id) {
    const device = this.devices.find((one) => one.id === id);
    if (device && !device.is_on) return { state: 'off' };
    const added = this.#added.get(id);
    if (!added) return this.states.get(id) ?? { state: 'waiting' };
    const at = Math.floor((Date.now() - added.at) / STEP_LASTS) - 1;
    if (at < 0) return { state: 'waiting' };
    if (device.address.endsWith('.99')) return { state: 'failed', step: 'find', error: unreachable(device.address) };
    if (added.password === 'wrong' && at > 3) return { state: 'failed', step: 'sign_in', error: refused() };
    if (at < STEPS.length) return { state: 'applying', step: STEPS[at] };
    this.#added.delete(id);
    this.states.set(id, { state: 'applied' });
    Object.assign(device.seen, { maker: 'Example', model: 'EX-3215', firmware: '11.8.61', way: { encrypted: false, method: 'digest' }, open: { ...device.seen.open, control: true, video: true } });
    if (!this.sensors.some((one) => one.device === id)) this.#camera(id, added.number, 1, device.name, { state: 'applied' });
    return this.states.get(id);
  }

  /** The most urgent of the device and its cameras. */
  worst(id) {
    const order = ['off', 'applied', 'waiting', 'applying', 'failed'];
    const own = this.stateOf(id);
    if (own.state === 'off') return own;
    return this.sensors.filter((one) => one.device === id).map((one) => this.stateOf(one.id)).reduce((worst, one) => (order.indexOf(one.state) > order.indexOf(worst.state) ? one : worst), own);
  }
}

/** The scenes of the viewing area only say which cameras there are: each is a device then. */
export function recordingOf(world) {
  if (world.recording) return world.recording;
  const all = new Recording();
  for (const { id, name, server } of world.system.cameras) all.add(server, Number(id.slice(-12)) - SENSOR, name);
  world.system.servers.filter((one) => one.site === SITE && one.role === 'active').forEach((one, at) => all.storages.push(storage(one.id, at + 1)));
  world.recording = all;
  return all;
}

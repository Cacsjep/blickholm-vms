// The actions of the fake system for devices, cameras, rules and storages.
import { failure } from '../../tray/fake/data.js';
import { idOf } from './data.js';
import { recordingOf, rule } from './devices.js';
import { searched } from './search.js';

const PAGE = 200;

const failed = (code, error, values) => ({ state: 'failed', error: failure(code, error, values) });
const thing = (one) => ({ state: 'done', thing: one });
const things = (list) => ({ state: 'done', things: list });
const done = () => ({ state: 'done' });
const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.id < b.id ? -1 : 1);

/** The settings of a device that belong to one thing: `transport.<id of the stream>`. The fake keeps them so. */
const setting = (device, key, usual) => device.settings[key] ?? usual;

/** The bits a second that a running stream sends. */
const BITS = { h265: 4_200_000, h264: 600_000, g711u: 64_000 };

/** What the streams do now, as the recording server tells it. */
function running(it, sensor) {
  const { does } = show(it, sensor);
  const wants = ({ kind, id }) => does.some(({ rule: { record: recorded, while: lasts }, stream }) => (kind === 'video' ? lasts === 'always' && stream === id : recorded[kind]));
  const streams = it.streams.filter((one) => one.sensor === sensor.id).map((stream) => {
    const isGivenUp = it.givenUp.has(stream.id);
    const isRecording = wants(stream) && !isGivenUp;
    // Motion is looked for in the small one, so it always runs.
    const isRunning = isRecording || (stream.kind === 'video' && stream.name === 'Small');
    return {
      stream: stream.id, name: stream.name, kind: stream.kind, phase: isRunning ? 'running' : 'ready', step: null, error: null, again_in: null, needed_by: [],
      recording: isRecording, storage: null, recording_error: null, transport: 'UDP', transport_error: null, frames: isRunning ? 1200 : 0, bytes: isRunning ? Math.round(((performance.now() / 1000) * (BITS[stream.offer.codec] ?? 12_000)) / 8) : 0, lost: 0, dropped: 0, ended: 0,
      given_up: isGivenUp ? failure('pipeline.part_given_up', `The ${stream.kind} of the camera is not recorded for some minutes.`, { kind: stream.kind }) : null,
    };
  });
  return { sensor: sensor.id, motion: { on: false, value: 0, threshold: thresholdOf(it, sensor) }, streams, recorded_from: null, storages: [] };
}

const thresholdOf = (it, sensor) => setting(it.devices.find((one) => one.id === sensor.device), `threshold.${sensor.id}`, 50);

function show(it, sensor) {
  const device = it.devices.find((one) => one.id === sensor.device);
  const streams = it.streams.filter((one) => one.sensor === sensor.id);
  const storages = it.storages.filter((one) => one.server === device.server);
  const reaching = it.rules.filter((one) => one.is_on && (one.cameras.which === 'any' || one.cameras.sensors.includes(sensor.id)) && !one.but_not.includes(sensor.id));
  return {
    sensor, device, server: { id: device.server, name: 'REC-01' }, state: it.stateOf(sensor.id), device_state: it.stateOf(device.id), notices: device.notices,
    sensitivity: setting(device, `sensitivity.${sensor.id}`, 50),
    threshold: thresholdOf(it, sensor),
    streams: streams.map((stream, at) => ({ stream, transport: setting(device, `transport.${stream.id}`, 'udp'), uses: stream.kind !== 'video' ? [] : at ? ['live_small', 'analysis'] : ['live'], state: it.stateOf(stream.id) })),
    does: reaching.map((one) => {
      const named = storages.find(({ name }) => name === one.record.storage);
      const used = named ?? storages.find((two) => two.is_default);
      return { rule: one, stream: streams[one.record.stream === 'large' ? 0 : 1]?.id ?? null, storage: used?.id ?? null, storage_name: used?.name ?? null, is_other_storage: !!one.record.storage && !named, days: one.record.days ?? used?.keep.days ?? null };
    }),
  };
}

function setDevice(it, device, given) {
  const { password, path, port, ...plain } = given;
  if (given.address && !/^(\d{1,3}\.){3}\d{1,3}$/.test(given.address)) return failed('device.address_invalid', 'This is not an IPv4 address.', { given: given.address });
  Object.assign(device, plain, port !== undefined && { port: port || null }, path && { settings: { ...device.settings, path } });
  if (given.is_on !== false) it.restart(device.id, password);
  return thing(device);
}

function changedRule(one, given) {
  const { name = one.name, while: lasts = one.while, is_on: isOn = one.is_on, any_camera: any, cameras, but_not: butNot = one.but_not, ...record } = given;
  const which = any ? { which: 'any' } : cameras ? { which: 'these', sensors: cameras } : one.cameras;
  return Object.assign(one, { name, while: lasts, is_on: isOn, but_not: butNot, cameras: which, record: { ...one.record, ...record, days: (record.days ?? one.record.days) || null, storage: (record.storage ?? one.record.storage) || null } });
}

const setStream = (it, stream, { transport, always_runs: always, width, height, ...wish }) => {
  const device = it.devices.find(({ id }) => id === it.sensors.find((one) => one.id === stream.sensor).device);
  if (transport) device.settings[`transport.${stream.id}`] = transport;
  if (always !== undefined) stream.always_runs = always;
  if (width !== undefined) stream.wish.size = width ? { width, height } : null;
  for (const [key, value] of Object.entries(wish)) stream.wish[key] = value === 'automatic' || !value ? null : value;
  return thing(stream);
};

/** By name: which list the target is in, and what is done with it. */
const WORK = {
  'server.children': ['servers', (it, { id }, { after }) => {
    const all = it.devices.filter((one) => one.server === id).sort(byName);
    const from = after ? all.findIndex((one) => one.id === after) + 1 : 0;
    if (after && !from) return failed('thing.gone', 'The device is not there any more.', { kind: 'device', id: after });
    return things(all.slice(from, from + PAGE).map((one) => ({ kind: 'device', state: it.worst(one.id), ...one })));
  }],
  'device.add': ['servers', (it, { id }, given) => {
    if (!/^(\d{1,3}\.){3}\d{1,3}$/.test(given.address)) return failed('device.address_invalid', 'This is not an IPv4 address.', { given: given.address });
    if (it.devices.some((one) => one.server === id && one.address === given.address)) return failed('device.address_taken', 'There is a device with this address already.');
    if (given.password && !given.login) return failed('device.login_needed', 'A password was entered without a user name.');
    const added = it.begin(id, given);
    return thing(it.devices.find((one) => one.id === added));
  }],
  'device.set': ['devices', setDevice],
  // The recording server connects anew, and what it finds then counts.
  'device.trust': ['devices', (it, device) => {
    it.restart(device.id);
    return thing(device);
  }],
  'device.retry': ['devices', (it, device) => {
    it.restart(device.id);
    const cameras = it.sensors.filter((one) => one.device === device.id).map(({ id }) => id);
    for (const { id, sensor } of it.streams) if (cameras.includes(sensor)) {
      it.states.set(id, { state: 'applied' });
      it.givenUp.delete(id);
    }
    return done();
  }],
  'device.remove': ['devices', (it, device) => {
    it.devices = it.devices.filter((one) => one !== device);
    it.sensors = it.sensors.filter((one) => one.device !== device.id);
    return done();
  }],
  'device.children': ['devices', (it, device) => {
    it.stateOf(device.id);
    return things(it.sensors.filter((one) => one.device === device.id).map((one) => ({ kind: 'sensor', state: it.stateOf(one.id), ...one })));
  }],
  'sensor.show': ['sensors', (it, sensor) => ({ state: 'done', value: show(it, sensor) })],
  'stream.state': ['sensors', (it, sensor) => ({ state: 'done', value: running(it, sensor) })],
  'motion.set': ['sensors', (it, sensor, given) => {
    const { settings } = it.devices.find((one) => one.id === sensor.device);
    for (const [key, value] of Object.entries(given)) settings[`${key}.${sensor.id}`] = value;
    return done();
  }],
  'stream.set': ['streams', setStream],
  'rule.set': ['rules', (it, one, given) => thing(changedRule(one, given))],
  'rule.remove': ['rules', (it, one) => {
    it.rules = it.rules.filter((other) => other !== one);
    return done();
  }],
  'storage.list': ['servers', (it, { id }) => things(it.storages.filter((one) => one.server === id))],
  'storage.set': ['storages', (it, one, { days, limit_gb: limit, is_default: isDefault, ...given }) => {
    if (isDefault === false) return failed('storage.default_needed', 'Each recording server needs a default.');
    if (isDefault) for (const other of it.storages) if (other.server === one.server) other.is_default = other === one;
    Object.assign(one, given, { keep: { days: days ?? one.keep.days, limit_gb: limit === undefined ? one.keep.limit_gb : limit || null } });
    return thing(one);
  }],
};

const CHANGES = /\.(add|set|remove|trust|retry)$/;

/** The results of an action, or null when it is none of these. */
export async function record(world, name, { targets, with: given = {} }) {
  const it = recordingOf(world);
  if (CHANGES.test(name)) await new Promise((next) => { setTimeout(next, 400); });
  if (name === 'device.search') return Promise.all(targets.ids.map(async (id) => ({ target: id, ...await searched(it) })));
  if (name === 'rule.list') return [things(it.rules)];
  if (name === 'rule.add') {
    const added = changedRule(rule(100 + it.rules.length, given.name), given);
    added.id = idOf(41_000 + Math.floor(performance.now()));
    it.rules.push(added);
    return [thing(added)];
  }
  if (!Object.hasOwn(WORK, name)) return null;
  const [list, work] = WORK[name];
  const all = list === 'servers' ? world.system.servers : it[list];
  return targets.ids.map((id) => {
    const target = all.find((one) => one.id === id);
    if (!target) return { target: id, ...failed('targets.not_found', 'It is not there.', { kind: list.slice(0, -1), id }) };
    if (world.failsOnce.delete(`${name} ${id}`)) return { target: id, ...failed('database.timed_out', 'The database did not answer in time.') };
    return { target: id, ...work(it, target, given) };
  });
}

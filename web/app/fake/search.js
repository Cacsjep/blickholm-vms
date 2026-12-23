// What `device.search` finds in the fake system. Each entry has the shape of the service; a camera may leave out
// all but its address.
import { failure } from '../../tray/fake/data.js';

const LASTS = 5_000;

const entry = (address, given = {}) => ({ driver: 'onvif', address, port: null, services: [`http://${address}/onvif/device_service`], name: null, model: null, serial: null, mac: null, about: [], how: 'ws_discovery', known: null, ...given });

const FEW = [
  entry('192.0.2.40', { name: 'Gate 2', model: 'EX-3215', about: ['location/city/Example'] }),
  entry('192.0.2.41', { name: '  EX-3245\n\u202eNorth\u0007 ', model: 'EX-3245' }),
  entry('192.0.2.42', { port: 8080 }),
  // It answers in both ways.
  entry('192.0.2.40', { driver: 'rtsp', services: [], name: 'Gate 2', how: 'mdns' }),
  // These texts are shown as they are.
  entry('192.0.2.43', { name: '<b>Lift</b> & a camera whose name somebody made much longer than any list has room for', model: 'EX-1' }),
  entry('198.51.100.2', { name: 'Entrance', model: 'EX-3215' }),
];

const many = () => [...FEW, ...Array.from({ length: 494 }, (_, at) => entry(at < 250 ? `203.0.113.${at + 1}` : `198.51.100.${at - 240}`, { name: `Hall ${at + 1}`, model: at % 3 ? 'EX-3215' : 'EX-3245' }))];

const blocked = () => failure('driver.discover.blocked', 'REC-01 cannot search in its network: the firewall refused it. Type the address.', { server: 'REC-01', network: '192.0.2.0/24', reason: 'permission denied', step: 'find' });

const failed = (error) => () => ({ error });

/** By the word a scene sets as `search` of the recording: what comes of it, and at once unless `lasts` says otherwise. */
const ENDS = {
  running: { lasts: 3_600_000, end: () => ({ found: FEW }) },
  many: { end: () => ({ found: many() }) },
  few: { end: () => ({ found: FEW }) },
  none: { end: () => ({ found: [] }) },
  blocked: { end: () => ({ found: [], errors: [blocked()] }) },
  partly: { end: () => ({ found: FEW, errors: [failure('devices.search_failed', 'A part of the search ended by a mistake of ours.')] }) },
  busy: { end: failed(failure('devices.search_running', 'This recording server is searching for somebody else.')) },
  not_allowed: { end: failed(failure('action.not_allowed', 'You may not do this here.', { action: 'device.search', right: 'configure' })) },
  not_accepted: { end: failed(failure('device.search_not_accepted', 'This recording server does not belong to the system yet.')) },
  not_connected: { end: failed(failure('client.unreachable', 'No connection to 192.0.2.21:7444.', { address: '192.0.2.21:7444', reason: 'connection refused' })) },
};

/** The result for one server. `it`: the recording of the scene. */
export async function searched(it) {
  const { lasts = 300, end } = ENDS[it.search] ?? { ...ENDS.few, lasts: LASTS };
  await new Promise((done) => { setTimeout(done, lasts); });
  const { error, found, errors = [] } = end();
  if (error) return { state: 'failed', error };
  const known = (address) => it.devices.find((one) => one.address === address)?.id ?? null;
  return { state: 'done', value: { found: found.map((one) => ({ ...one, known: known(one.address) })), errors } };
}

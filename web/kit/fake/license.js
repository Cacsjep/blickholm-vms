// Fake answers for <ak-license>, for the gallery and for building a page without a camera.
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

const SERIAL = 'B8A44F000000';
const PAGE = `https://example.com/license?app=demoapp&serial=${SERIAL}`;
const base = { serial: SERIAL, app: 'demoapp', page: PAGE, kind: null, until: null, daysLeft: null, issued: null, entered: false };
const STATES = {
  licensed: { ...base, state: 'licensed', allowed: true, sentence: 'Licensed for this device', kind: 'paid', issued: '2026-12-12', entered: true },
  demo: { ...base, state: 'demo', allowed: true, sentence: 'Demo, 12 days left', kind: 'demo', until: '2027-01-10', daysLeft: 12, issued: '2026-12-12', entered: true },
  lastday: { ...base, state: 'demo', allowed: true, sentence: 'Demo, ends today', kind: 'demo', until: '2027-01-10', daysLeft: 1, issued: '2026-12-12', entered: true },
  missing: { ...base, state: 'missing', allowed: false, sentence: 'No license. Enter a license key, or get a demo key' },
  expired: { ...base, state: 'expired', allowed: false, sentence: 'The demo ended on 2026-12-01. Enter a license key', kind: 'demo', until: '2026-12-01', entered: true },
  other: { ...base, state: 'other-device', allowed: false, sentence: 'The license key is for another device. Enter the key for this device\'s serial number', entered: true },
  invalid: { ...base, state: 'invalid', allowed: false, sentence: 'This license key is not valid. It was changed or typed wrong: copy it again as it came.', entered: true },
  off: { ...base, state: 'off', allowed: true, sentence: 'Licensing is off in this build, for development. The app runs without a key', page: null },
  noserial: { ...base, state: 'no-serial', allowed: false, sentence: 'The license cannot be checked: The device did not say its serial number', serial: null, page: 'https://example.com/license?app=demoapp&serial=' },
};
const kept = new Map(); // the state per fake address, so that each example has its own

/** Like the app: a key with three parts that starts with AK1. is taken, "other" in it is for another device. */
function enter(key) {
  if (!/^AK1\.[\w-]+\.[\w-]+$/.test(key)) return Object.assign(new Error('This is not a license key. Copy the whole key, it starts with AK1.'), { status: 422 });
  if (/other/i.test(key)) return Object.assign(new Error(STATES.other.sentence), { status: 422 });
  return /demo/i.test(key) ? STATES.demo : STATES.licensed;
}

/**
 * Answers for the paths the gallery uses. Returns undefined for any other path.
 *   fake/license            no license yet; a key that starts with AK1. and has three parts is taken
 *                           ("demo" in it gives a demo, "other" in it is refused as a key for another device)
 *   fake/license-licensed, -demo, -lastday, -expired, -other, -invalid, -noserial, -off   one state each, keys can be entered
 *   fake/license-refuse     every key is refused: the file cannot be written
 *   fake/license-error      the app does not answer
 *   fake/license-slow       reading takes three seconds
 *   fake/admin/license-low, fake/view/license-low     a user who may only read: the first is refused, the second answers
 *   fake/admin/license-denied (and lower)              a user who may not read it at all
 */
export async function fakeLicense(method, path, data) {
  const [, level, rest] = /^fake\/(admin|op|view)\/(.*)$/.exec(path.split('?')[0]) || [];
  const name = level ? `fake/${rest}` : path.split('?')[0];
  if (!name.startsWith('fake/license')) return undefined;
  const no = Object.assign(new Error('Your user is not allowed to see this'), { status: 403 });
  if (name === 'fake/license-denied') return no;
  if (level && level !== 'view') return no;
  if (name === 'fake/license-error') { await wait(300); return new Error('The camera did not answer'); }
  if (!kept.has(name)) kept.set(name, STATES[name.slice('fake/license-'.length)] || (name === 'fake/license-low' ? STATES.demo : STATES.missing));
  if (method === 'GET') { await wait(name === 'fake/license-slow' ? 3000 : 150); return { ...kept.get(name) }; }
  await wait(400);
  if (name === 'fake/license-refuse') return Object.assign(new Error('The license key could not be kept: license.key could not be written: No space left on device'), { status: 500 });
  if (method === 'DELETE') { kept.set(name, STATES.missing); return { ...STATES.missing }; }
  const now = enter(String(data?.key || ''));
  if (now instanceof Error) return now;
  kept.set(name, now);
  return { ...now };
}

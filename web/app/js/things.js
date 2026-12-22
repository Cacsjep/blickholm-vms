// The devices of the recording servers and their cameras, as far as the page has read them: 200 devices at a
// time when a server is opened, the cameras of a device when that is opened. What is on the screen is read again
// now and then.
import { readOf } from './act.js';
import { compare } from '../../js/lang.js';

/** As many devices as the service gives in one answer. */
const PAGE = 200;
/** So many reads run at the same time. */
const AT_ONCE = 4;
/** While everything is read for a search, the tree is drawn anew no more often than this, in milliseconds. */
const DRAWN_EVERY = 500;
/** What an answer says about something that is not there any more. */
const GONE = ['thing.gone', 'targets.not_found', 'device.not_found', 'media.not_visible'];

export const isGone = (problem) => GONE.includes(problem?.code);

const keyOf = (kind, id) => `${kind}/${id}`;

/** Runs `work` for each of `list`, some at the same time, for as long as `goes()`. */
export async function each(list, work, goes = () => true) {
  const waiting = [...list];
  const one = async () => { while (waiting.length && goes()) await work(waiting.shift()); };
  await Promise.all(Array.from({ length: AT_ONCE }, one));
}

export class Things {
  #devices = new Map();
  #sensors = new Map();
  /** What was read of a server or a device, by its key: `{ pages, isWhole, reading, problem }`. `pages`: the ids
   *  in the order of the service. */
  #places = new Map();
  /** What is on the screen, by who shows it. */
  #watched = new Map();
  #turn = 0;
  #sought = new Map();
  #sorted = new Map();
  #isReadingAll = false;
  #changed;

  /** `changed()` runs when something else is known. */
  constructor(changed) {
    this.#changed = changed;
  }

  device(id) { return this.#devices.get(id); }
  sensor(id) { return this.#sensors.get(id); }

  devicesOf(server) {
    return this.#list(keyOf('server', server), (a, b) => compare(a.name, b.name) || (a.id < b.id ? -1 : 1));
  }

  sensorsOf(device) {
    return this.#list(keyOf('device', device), (a, b) => a.number - b.number);
  }

  /** Every known camera as the viewing area needs it. */
  cameras() {
    return [...this.#sensors.values()].map(({ id, name, device }) => ({ id, name, server: this.device(device)?.server ?? null }));
  }

  #list(key, order) {
    if (!this.#sorted.has('all')) this.#sorted.set('all', this.#group());
    if (!this.#sorted.has(key)) this.#sorted.set(key, (this.#sorted.get('all').get(key) ?? []).sort(order));
    return this.#sorted.get(key);
  }

  /** Everything by the key of what it lies under, so that no list looks through all of it. */
  #group() {
    const groups = new Map();
    const put = (key, one) => { if (groups.has(key)) groups.get(key).push(one); else groups.set(key, [one]); };
    for (const one of this.#devices.values()) put(keyOf('server', one.server), one);
    for (const one of this.#sensors.values()) put(keyOf('device', one.device), one);
    return groups;
  }

  #place(kind, id) {
    const key = keyOf(kind, id);
    if (!this.#places.has(key)) this.#places.set(key, { pages: [], isWhole: false, reading: null, problem: null });
    return this.#places.get(key);
  }

  /** How much is known of what lies under a server or a device: `{ isWhole, problem }`. */
  below({ kind, id }) { return this.#place(kind, id); }

  #tell() {
    this.#sorted.clear();
    this.#changed();
  }

  /** Takes over a thing as an action or an answer gave it. */
  put(kind, thing) {
    const all = kind === 'device' ? this.#devices : this.#sensors;
    all.set(thing.id, { state: { state: 'waiting' }, ...all.get(thing.id), ...thing });
    this.#sought.delete(keyOf(kind, thing.id));
    this.#tell();
  }

  /** It was removed. */
  drop(id) {
    this.#forget(id);
    this.#tell();
  }

  #forget(id) {
    for (const sensor of this.sensorsOf(id)) this.#sensors.delete(sensor.id);
    this.#places.delete(keyOf('device', id));
    this.#sensors.delete(id);
    this.#devices.delete(id);
    for (const { pages } of this.#places.values()) pages.forEach((page, at) => { if (page.includes(id)) pages[at] = page.filter((one) => one !== id); });
  }

  /** Reads on: the next devices of a server, or the cameras of a device. `quiet`: the caller tells it. */
  more({ kind, id }, { quiet = false } = {}) {
    const place = this.#place(kind, id);
    if (!place.isWhole) place.reading ??= this.#readOn(kind, id, place, quiet);
    return place.reading ?? Promise.resolve();
  }

  async #readOn(kind, id, place, quiet) {
    try {
      if (kind === 'server') await this.#readDevices(id, place.pages.length);
      else await this.#readSensors(id);
      place.problem = null;
    } catch (problem) {
      place.problem = problem;
    }
    place.reading = null;
    if (!quiet) this.#tell();
  }

  async #readDevices(server, wanted) {
    const place = this.#place('server', server);
    const at = Math.min(wanted, place.pages.length);
    const after = place.pages.slice(0, at).flat().at(-1);
    let rows;
    try {
      rows = await readOf('server.children', server, after ? { after } : {});
    } catch (problem) {
      if (!after || !isGone(problem)) throw problem;
      // The device to read on after was removed, so it begins anew. What is known stays until then.
      Object.assign(place, { pages: [], isWhole: false });
      return;
    }
    const ids = rows.map(({ id }) => id);
    const now = new Set(ids);
    const before = place.pages[at] ?? [];
    const last = before.findLastIndex((id) => now.has(id));
    const isLast = rows.length < PAGE;
    before.forEach((id, i) => {
      // What stood behind the last one that is still here has only moved to the next page.
      const isElsewhere = place.pages.some((page, other) => other !== at && page.includes(id));
      if (!now.has(id) && !isElsewhere && (isLast || i < last)) this.#forget(id);
    });
    for (const row of rows) this.#devices.set(row.id, row);
    place.pages[at] = ids;
    if (isLast) place.pages.length = at + 1;
    if (at === place.pages.length - 1) place.isWhole = isLast;
  }

  async #readSensors(device) {
    const rows = await readOf('device.children', device);
    const now = new Set(rows.map(({ id }) => id));
    for (const { id } of this.sensorsOf(device)) if (!now.has(id)) this.#sensors.delete(id);
    for (const row of rows) this.#sensors.set(row.id, row);
    Object.assign(this.#place('device', device), { isWhole: true, problem: null });
  }

  /** `nodes`: the servers and devices whose children `who` shows. They are kept up to date. */
  watch(who, nodes) {
    this.#watched.set(who, nodes.map(({ kind, id }) => ({ kind, id })));
  }

  /** Reads again some of what is on the screen, the next part each time. */
  async round() {
    const due = [...this.#watched.values()].flat().flatMap(({ kind, id }) => (kind === 'server'
      ? this.#place(kind, id).pages.map((_, at) => () => this.#readDevices(id, at))
      : this.#place(kind, id).isWhole ? [() => this.#readSensors(id)] : []));
    if (!due.length) return;
    const now = Array.from({ length: Math.min(AT_ONCE, due.length) }, (_, at) => due[(this.#turn + at) % due.length]);
    this.#turn = (this.#turn + now.length) % due.length;
    // Why one could not be read is said by the next one that somebody asks for.
    await Promise.allSettled(now.map((read) => read()));
    this.#tell();
  }

  /** How a device is now, read from its page. Null: it is not there any more. */
  async follow(id) {
    const server = this.device(id)?.server;
    if (!server) return null;
    const place = this.#place('server', server);
    const at = place.pages.findIndex((page) => page.includes(id));
    if (at >= 0) await this.#readDevices(server, at);
    const isFound = () => place.pages.some((page) => page.includes(id));
    for (let next = 0; !isFound(); next += 1) {
      await this.#readDevices(server, next);
      if (place.isWhole && next >= place.pages.length - 1) break;
    }
    if (!isFound()) this.#forget(id);
    this.#tell();
    return this.device(id) ?? null;
  }

  /** Reads a camera and the device it belongs to. */
  async learn(id) {
    const { sensor, device, state, device_state: deviceState, notices } = await readOf('sensor.show', id);
    this.put('device', { state: deviceState, notices, ...device });
    this.put('sensor', { ...sensor, state });
  }

  /**
   * Looks for a device or a camera that an address names and nobody has read yet. Gives `{ problem }`, or null when
   * it is not there; the first call begins to look. `servers`: where devices can be.
   */
  seek({ kind, id }, servers) {
    const key = keyOf(kind, id);
    if (!this.#sought.has(key)) {
      this.#sought.set(key, { problem: null });
      this.#find(kind, id, servers).then(
        () => this.#sought.set(key, null),
        (problem) => this.#sought.set(key, isGone(problem) ? null : { problem }),
      ).then(() => this.#tell());
    }
    return this.#sought.get(key);
  }

  seekAgain({ kind, id }) {
    this.#sought.delete(keyOf(kind, id));
    this.#tell();
  }

  async #find(kind, id, servers) {
    if (kind === 'sensor') {
      await this.learn(id);
      return;
    }
    // A device is asked for its cameras, and one of them says which server it is at.
    const [first] = await readOf('device.children', id);
    if (first) {
      await this.learn(first.id);
      return;
    }
    for (const server of servers) {
      const place = this.#place('server', server.id);
      while (!this.device(id) && !place.isWhole && !place.problem) await this.more({ kind: 'server', id: server.id }, { quiet: true });
      if (this.device(id)) return;
    }
    const unread = servers.map((server) => this.#place('server', server.id).problem).find(Boolean);
    if (unread) throw unread;
  }

  get isReadingAll() { return this.#isReadingAll; }

  /** Reads everything there is, for the search, as long as `goes()`. */
  async everything(servers, goes) {
    if (this.#isReadingAll) return;
    const open = (kind, list) => list.filter(({ id }) => { const { isWhole, problem } = this.#place(kind, id); return !isWhole && !problem; });
    if (!open('server', servers).length && !open('device', [...this.#devices.values()]).length) return;
    this.#isReadingAll = true;
    const drawn = setInterval(() => this.#tell(), DRAWN_EVERY);
    await each(open('server', servers), async ({ id }) => {
      const place = this.#place('server', id);
      while (goes() && !place.isWhole && !place.problem) await this.more({ kind: 'server', id }, { quiet: true });
    }, goes);
    await each(open('device', [...this.#devices.values()]), ({ id }) => this.more({ kind: 'device', id }, { quiet: true }), goes);
    clearInterval(drawn);
    this.#isReadingAll = false;
    this.#tell();
  }
}

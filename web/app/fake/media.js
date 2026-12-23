// A recording server that exists only in this page: something like a WebSocket that answers the requests of the
// media connection (web/app/js/viewing/connection.js) with pictures made here.
import { failure } from '../../tray/fake/data.js';
import { writeFrame } from '../js/viewing/wire.js';
import { FakeParts } from './beside.js';
import { readTrouble } from './cameras.js';
import { Pictures, RATE } from './pictures.js';
import { gapAt, GROUP, hasGroup, isMotion, nearestGroup } from './recordings.js';

const STATE_EVERY = 3000;
const BREAKS_AFTER = 5000;
const FRAME = 1000 / RATE;
/** Pictures after the wanted one that a jump sends too. */
const MORE = 3;

/** The cameras whose pictures the recording server cannot look at, so it finds motion by the size of the frames. */
const BY_SIZES = [36];
const noPictures = () => failure('motion.no_worker', 'The program that looks at the pictures does not start (bh-worker: file not found): install the recording server again.', { path: 'bh-worker', reason: 'file not found' });
/** How often what moves is told, in milliseconds. */
const MOVES_EVERY = 200;

const pause = (time) => new Promise((done) => { setTimeout(done, time); });
/** How much moves, from 0 to 100: a little always, and much while there is motion. */
const activityOf = (number, time) => Math.round((isMotion(number, time) ? 70 : 15) + 12 * Math.sin(time / 900));
const foundBy = (number) => (BY_SIZES.includes(number) ? { detected_by: 'frame_sizes', detected_why: noPictures() } : { detected_by: 'pictures', detected_why: null });
/** The cells of the box that goes through the lower part of a picture (pictures.js), as the recording server sends them. */
function cellsAt(time) {
  const bytes = new Uint8Array((64 * 36) / 8);
  const middle = ((time % 10_000) / 10_000) * 64;
  for (let y = 26; y < 30; y += 1) {
    for (let x = Math.max(0, Math.floor(middle - 4)); x < Math.min(64, middle + 4); x += 1) bytes[(y * 64 + x) >> 3] |= 1 << (x % 8);
  }
  return btoa(String.fromCharCode(...bytes));
}
const iso = (ms) => (ms === null ? null : new Date(ms).toISOString());

/** `trouble(server)`: what is wrong with the whole connection: "refused", "breaks", "silent" or null. */
export function fakeSocket(path, trouble) {
  return new FakeSocket(new URLSearchParams(path.split('?')[1]).get('server'), trouble);
}

class FakeSocket {
  #tracks = new Map();
  #isOpen = false;
  #breaks = null;

  constructor(server, trouble) {
    const how = trouble(server);
    if (how === 'silent') return;
    setTimeout(() => {
      this.#isOpen = true;
      this.onopen?.({});
      if (how === 'refused') this.#refuse();
      if (how === 'breaks') this.#breaks = setTimeout(() => this.#end(), BREAKS_AFTER);
    }, 300);
  }

  #refuse() {
    this.say({ error: failure('media.not_accepted', 'This recording server does not belong to the system.') });
    this.#end();
  }

  #end() {
    this.close();
    this.onclose?.({ code: 1006, reason: '' });
  }

  close() {
    this.#isOpen = false;
    clearTimeout(this.#breaks);
    for (const track of this.#tracks.values()) track.stop();
    this.#tracks.clear();
  }

  say(message) {
    if (this.#isOpen) this.onmessage?.({ data: JSON.stringify(message) });
  }

  frame(frame) {
    if (this.#isOpen) this.onmessage?.({ data: writeFrame(frame) });
  }

  send(text) {
    const message = JSON.parse(text);
    if (message.do === 'open') {
      this.#tracks.get(message.track)?.stop();
      this.#tracks.set(message.track, new Track(this, message));
      return;
    }
    const tracks = message.tracks ?? [message.track];
    for (const track of tracks.map((number) => this.#tracks.get(number))) track?.[message.do]?.(message);
  }
}

class Track {
  #socket;
  #track;
  #number;
  #how;
  #timers = [];
  #moves = null;
  #pictures = null;
  #request = 0;
  #sequence = 0;
  #config = 0;
  #credit = 0;
  #wake = () => {};
  /** What takes the pictures of the group that is being made. */
  #made = () => {};
  #beside;
  /** The time up to which a recording that plays forward was sent, or null. */
  #sentTo = null;

  constructor(socket, { track, sensor }) {
    this.#socket = socket;
    this.#track = track;
    ({ number: this.#number, how: this.#how } = readTrouble(sensor));
    this.#beside = new FakeParts(this.#number, {
      say: (message) => this.#say(message),
      frame: (frame) => {
        this.#credit -= frame.data.length;
        this.#socket.frame({ track: this.#track, request: this.#request, ...frame });
      },
    });
  }

  #say(message) { this.#socket.say({ track: this.#track, ...message }); }

  parts(message) {
    this.#beside.want(message);
    if (this.#sentTo === null || !message.from) return;
    for (let time = Date.parse(message.from); time < this.#sentTo; time += FRAME) this.#beside.give(time);
  }

  /** What was asked for before ends. */
  #begin(request) {
    this.#sentTo = null;
    this.#request = request;
    this.#credit = 0;
    for (const timer of this.#timers) clearInterval(timer);
    this.#timers = [];
    this.#pictures?.stop();
    this.#pictures = null;
    this.#wake();
  }

  stop() {
    this.#begin(0);
    clearInterval(this.#moves);
  }

  /** What moves, for as long as it is wanted. */
  motion({ on }) {
    clearInterval(this.#moves);
    if (!on || this.#how) return;
    this.#moves = setInterval(() => {
      const now = Date.now();
      this.#say({ say: 'motion', time: iso(now), on: isMotion(this.#number, now), value: activityOf(this.#number, now), cells: BY_SIZES.includes(this.#number) ? null : cellsAt(now) });
    }, MOVES_EVERY);
  }

  more({ bytes }) {
    this.#credit += bytes;
    this.#wake();
  }

  #make(send) {
    this.#pictures = new Pictures(this.#number, {
      config: (config) => {
        this.#config += 1;
        const codec = this.#how === 'codec' ? 'hvc1.31.0.L255.B0' : config.codec;
        this.#say({ say: 'config', config: this.#config, ...config, codec });
      },
      out: send,
    });
    return this.#pictures;
  }

  #frame({ data, time, start }, flags = {}) {
    this.#sequence += 1;
    this.#credit -= data.length;
    this.#socket.frame({ track: this.#track, request: this.#request, time: Math.round(time * 1000), duration: 1_000_000 / RATE, config: this.#config, sequence: this.#sequence, data, start, ...flags });
  }

  // ---------- live

  live({ req }) {
    this.#begin(req);
    if (this.#how === 'refused') {
      this.#say({ say: 'error', req, error: failure('action.not_allowed', 'You may not do this.', { right: 'see', action: 'archive.timeline' }) });
      return;
    }
    const isStuck = ['starting', 'waiting', 'last_known'].includes(this.#how);
    const tell = () => this.#say({ say: 'state', ...this.#state(isStuck) });
    tell();
    this.#timers.push(setInterval(tell, STATE_EVERY));
    if (this.#how === 'last_known') this.#lastKnown();
    if (isStuck) return;
    this.#beside.begin();
    const pictures = this.#make((picture) => {
      this.#beside.give(picture.time);
      this.#frame(picture);
    });
    let count = 0;
    this.#timers.push(setInterval(() => {
      pictures.add(Date.now(), count % (2 * RATE) === 0);
      count += 1;
    }, FRAME));
  }

  #state(isStuck) {
    const base = { ...this.#beside.told, error: null, again_in: null, motion: isStuck ? { on: false, value: 0, threshold: 50 } : { ...foundBy(this.#number), on: isMotion(this.#number, Date.now()), value: activityOf(this.#number, Date.now()), threshold: 50 } };
    if (this.#how === 'waiting') return { ...base, phase: 'waiting', step: 'sign_in', error: failure('driver.sign_in', 'The camera refused the user name or the password: enter them again at the device.'), again_in: 12 };
    if (isStuck) return { ...base, phase: 'preparing', step: this.#how === 'starting' ? 'sign_in' : 'find' };
    return { ...base, phase: 'running', step: null };
  }

  async #lastKnown() {
    const pictures = this.#make((picture) => this.#frame(picture, { lastKnown: true }));
    await pictures.add(Date.now() - 3 * 60_000, true);
    await pictures.flush();
  }

  // ---------- the recordings

  /** The group that begins at `from`, or its start point alone, as a list. */
  async #group(from, isKey) {
    const made = [];
    this.#made = (picture) => made.push(picture);
    const pictures = this.#pictures ?? this.#make((picture) => this.#made(picture));
    const count = isKey ? 1 : GROUP / FRAME;
    for (let at = 0; at < count; at += 1) await pictures.add(from + at * FRAME, at === 0);
    await pictures.flush();
    return made;
  }

  async goto({ req, at, frames }) {
    this.#begin(req);
    this.#beside.begin();
    const time = Date.parse(at);
    const from = Math.floor(time / GROUP) * GROUP;
    const near = { before: iso(nearestGroup(this.#number, from - GROUP, -1)), after: iso(nearestGroup(this.#number, from + GROUP, 1)) };
    if (!hasGroup(this.#number, from)) {
      this.#say({ say: 'position', req, from: null, to: null, ...near, gap: gapAt(this.#number, time), frames: 0 });
      return;
    }
    if (this.#how === 'slow') await pause(1500);
    if (this.#request !== req) return;
    // From the start point to the wanted picture and a few more, each sent as soon as it is made.
    const count = frames === 'key' ? 1 : Math.min(GROUP / FRAME, Math.floor((time - from) / FRAME) + 1 + MORE);
    this.#say({ say: 'position', req, from: iso(from), to: iso(from + GROUP), ...near, gap: null, frames: count });
    // One is kept back, because the last one has to say that it is the last.
    let held = null;
    const pictures = this.#make((picture) => {
      if (held) this.#frame(held);
      held = picture;
    });
    for (let place = 0; place < count; place += 1) await pictures.add(from + place * FRAME, place === 0);
    await pictures.flush();
    if (this.#request !== req || !held) return;
    if (frames !== 'key') this.#beside.give(time, false);
    this.#frame(held, { last: true });
  }

  async play({ req, from, direction, frames }) {
    this.#begin(req);
    this.#beside.begin();
    const isWithParts = direction !== 'backward' && frames !== 'key';
    const way = direction === 'backward' ? -1 : 1;
    let next = nearestGroup(this.#number, Date.parse(from), way);
    let before = Math.floor(Date.parse(from) / GROUP) * GROUP - way * GROUP;
    while (next !== null) {
      const isAfterGap = next !== before + way * GROUP;
      if (isAfterGap) this.#say({ say: 'position', req, from: iso(next), to: null, before: null, after: null, gap: gapAt(this.#number, before + way * GROUP), frames: 0 });
      const group = await this.#group(next, frames === 'key');
      if (this.#request !== req) return;
      while (this.#credit <= 0) {
        await new Promise((done) => { this.#wake = done; });
        if (this.#request !== req) return;
      }
      const gapBefore = !hasGroup(this.#number, next - GROUP);
      group.forEach((picture, place) => {
        if (isWithParts && picture.time >= Date.parse(from)) this.#beside.give(picture.time);
        this.#frame(picture, { gapBefore: gapBefore && place === 0 });
      });
      if (isWithParts) this.#sentTo = next + GROUP;
      before = next;
      next = nearestGroup(this.#number, next + way * GROUP, way);
    }
    this.#say({ say: 'end', req });
  }
}

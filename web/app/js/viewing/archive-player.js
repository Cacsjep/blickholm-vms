// The recordings of one camera: gets frames for a time or a direction, decodes them a little ahead of the
// clock and draws what belongs to it. The clock is the session's; all times here are microseconds.
import { number, t } from '../../../js/lang.js';
import { Decoder } from './decoder.js';
import { awayState, problemState } from './face.js';
import { Rewind } from './rewind.js';
import { stamp, VIDEO } from './wire.js';

/** So many bytes may be on their way or wait here. */
const WINDOW = 4_000_000;
/** So much more may come at once when sound is switched on: it goes before the pictures that were sent already. */
const MORE = 1_000_000;
/** Pictures that are decoded ahead when playing forward, those still in the decoder included. */
const AHEAD = 8;
/** Pictures after the wanted one that are kept: a step on needs them. */
const LATER = 3;
/** A place without pictures that is longer than this is a gap, in case the server did not mark it. */
const LONG = 2_000_000;
/** From here on the clock is brought over a gap. */
const WORTH = 500_000;
/** After this long the first picture of a jump is shown, though it is not yet the wanted one. */
const SOON = 200;
/** After this long the reader is told how far the decoding is. */
const TELL = 500;

export class ArchivePlayer {
  #connection;
  #face;
  #sensor;
  #changed;
  #clock;
  #decoder = new Decoder({ picture: (image, time) => this.#came(image, time), failed: (problem, isFinal) => this.#failed(problem, isFinal) });
  #isUp = false;
  #wasUp = false;
  #down = { problem: null, againAt: null };
  #problem = null;
  /** What was asked for last: `{ way, keys }` with way "goto", "forward" or "backward". */
  #asked = null;
  #askedAt = 0;
  #request = 0;
  #configs = new Map();
  /** The number of the set-up the decoder has. */
  #setUp = null;
  #isBusy = false;
  #queue = [];
  #rewind = null;
  /** What a picture is beside its time: `{ end, gapBefore }`, until it comes out of the decoder. */
  #facts = new Map();
  #ready = [];
  #shown = null;
  #isInterim = false;
  /** Every frame of the answer came; and every picture of it. */
  #isWhole = false;
  #isDone = false;
  #inFlight = 0;
  #held = 0;
  #decoded = 0;
  #expected = 0;
  #gap = null;
  #isInGap = false;
  #isTold = false;
  #said = '';
  #beside;

  /** `clock()`: the time of the session. `changed()` runs when `view` is another one.
   *  `beside`: takes sound and metadata. */
  constructor({ camera, connection, face, clock, changed, beside }) {
    this.#beside = beside;
    beside.start(false, () => this.#wished());
    this.#connection = connection;
    this.#face = face;
    this.#sensor = camera.id;
    this.#clock = clock;
    this.#changed = changed;
    connection.add(this);
  }

  up() {
    this.#isUp = true;
    this.#wasUp = true;
    this.#problem = null;
    this.#configs.clear();
    this.#setUp = null;
    this.#connection.send({ do: 'open', track: this.track, sensor: this.#sensor, stream: 'auto', width: this.#face.width });
    this.#beside.opened();
    if (this.#beside.wish) this.#sendWish();
    if (this.#asked) this.#ask(this.#asked);
    this.#changed();
  }

  down(how) {
    this.#isUp = false;
    this.#down = how;
    this.#forget();
    this.#changed();
  }

  // ---------- what the session asks for, at the time of its clock

  /** The picture of the time; with `keys` only the start point before it, which is fast. */
  goto(keys) { this.#ask({ way: 'goto', keys }); }

  /** Everything from the time on, or back from it with `isBack`. */
  play(isBack, keys) { this.#ask({ way: isBack ? 'backward' : 'forward', keys }); }

  #ask(asked) {
    this.#forget();
    this.#asked = asked;
    this.#askedAt = performance.now();
    if (!this.#isUp || this.#problem?.isFinal) return;
    this.#request = this.#connection.request();
    const at = stamp(this.#clock() / 1000);
    const both = { req: this.#request, tracks: [this.track], frames: asked.keys ? 'key' : 'all' };
    if (asked.way === 'goto') {
      this.#connection.send({ do: 'goto', ...both, at });
      return;
    }
    this.#connection.send({ do: 'play', ...both, from: at, direction: asked.way });
    if (asked.way === 'backward') {
      this.#rewind = new Rewind({ decoder: this.#decoder, from: this.#clock(), keys: asked.keys, face: this.#face, setUp: (config) => this.#change(config), freed: (bytes) => { this.#held -= bytes; } });
    }
    this.#credit();
  }

  /** What was sent already has no sound yet, so it is wanted from the time that is shown. */
  #sendWish(isPlaying = false) {
    const { sound = false, metadata = false } = this.#beside.wish ?? {};
    this.#connection.send({ do: 'parts', tracks: [this.track], sound, metadata, ...(isPlaying && { from: stamp(this.#clock() / 1000) }) });
  }

  /** The reader switched something. */
  #wished() {
    if (!this.#isUp) return;
    const isPlaying = this.#asked?.way === 'forward' && !this.#asked.keys && this.#request !== 0;
    this.#sendWish(isPlaying);
    if (!this.#beside.wish || !this.#asked) return;
    // An answer that is over has to be given again; else the video goes on as it is.
    if ((this.#asked.way === 'goto' && this.#beside.wish.metadata) || (isPlaying && this.#isWhole)) this.#ask(this.#asked);
    else if (isPlaying) this.#allow(MORE);
  }

  #allow(bytes) {
    this.#inFlight += bytes;
    this.#connection.send({ do: 'more', track: this.track, bytes });
  }

  #forget() {
    this.#beside.begin();
    this.#decoder.reset();
    this.#rewind?.stop();
    this.#rewind = null;
    for (const { image } of this.#ready) image.close();
    this.#ready = [];
    this.#queue = [];
    this.#facts.clear();
    this.#shown = null;
    this.#gap = null;
    this.#request = 0;
    this.#isBusy = false;
    this.#isInterim = false;
    this.#isWhole = false;
    this.#isDone = false;
    this.#inFlight = 0;
    this.#held = 0;
    this.#decoded = 0;
    this.#expected = 0;
  }

  // ---------- what the server says

  config(message) {
    if (this.#beside.hears(message)) return;
    this.#configs.set(message.config, message);
    this.#feed();
  }

  parts(message) {
    this.#beside.parts(message);
  }

  position(message) {
    if (message.req !== this.#request) return;
    this.#expected = message.frames ?? 0;
    this.#gap = message.gap ?? null;
    // Nothing was recorded at this time, so nothing follows.
    if (this.#asked.way === 'goto' && message.frames === 0) {
      this.#isWhole = true;
      this.#isDone = true;
      this.#setGap(true);
    }
  }

  state() {
    // The recordings do not change with how the camera is now.
  }

  error(message) {
    if (message.req && message.req !== this.#request) return;
    if (this.#beside.hears(message)) return;
    this.#problem = message.error;
    this.#changed();
  }

  /** There is nothing more in this direction. */
  end(message) {
    if (message.req !== this.#request) return;
    this.#isWhole = true;
    this.#feed();
  }

  frame(frame) {
    if (frame.request !== this.#request) return;
    this.#inFlight -= frame.data.length;
    if (frame.kind !== VIDEO) {
      this.#beside.frame(frame);
      this.#credit();
      return;
    }
    this.#held += frame.data.length;
    this.#isWhole ||= frame.last;
    if (this.#rewind) this.#rewind.add(frame);
    else this.#queue.push(frame);
    this.#feed();
  }

  // ---------- decoding

  #feed() {
    if (!this.#request) return;
    if (this.#rewind) this.#rewind.work(this.#isWhole);
    else this.#feedForward();
    this.#credit();
  }

  #feedForward() {
    while (!this.#isBusy && this.#queue.length && this.#hasRoom()) {
      const [frame] = this.#queue;
      if (frame.config !== this.#setUp) {
        this.#changeBefore(frame);
        return;
      }
      this.#queue.shift();
      this.#held -= frame.data.length;
      this.#facts.set(frame.time, { end: frame.time + frame.duration, gapBefore: frame.gapBefore });
      this.#decoder.put(frame);
    }
    if (this.#isBusy || this.#queue.length || !this.#isWhole || this.#isDone) return;
    // A decoder may keep back its last pictures until more follows, and nothing does.
    this.#isBusy = true;
    const request = this.#request;
    this.#decoder.flush().then(() => {
      if (request !== this.#request) return;
      this.#isBusy = false;
      this.#isDone = true;
    });
  }

  #hasRoom() {
    return this.#decoder.queued + (this.#asked.way === 'goto' ? 0 : this.#ready.length) < AHEAD;
  }

  /** The next frame is of another stream or another set-up: what came before is finished first. */
  async #changeBefore({ config }) {
    const request = this.#request;
    if (!this.#configs.has(config)) return; // it comes with `config`, which feeds again
    this.#isBusy = true;
    if (this.#setUp !== null) await this.#decoder.flush();
    if (request === this.#request) await this.#change(config);
    if (request !== this.#request) return;
    this.#isBusy = false;
    this.#feed();
  }

  /** Gives the decoder the set-up of this number. Resolves to whether it can decode with it. */
  async #change(config) {
    if (config === this.#setUp) return true;
    if (!this.#configs.has(config)) return false;
    this.#setUp = config;
    return this.#decoder.configure(this.#configs.get(config));
  }

  /** The server sends only as much as it was allowed to, so a slow page never fills up. */
  #credit() {
    if (this.#asked?.way === 'goto' || !this.#request || this.#isWhole) return;
    const free = WINDOW - this.#held - this.#beside.held - this.#inFlight;
    // A group longer than the window has to come whole before it can be played backward.
    const isStarved = this.#rewind?.isWaiting && this.#inFlight <= 0;
    if (free < WINDOW / 2 && !isStarved) return;
    this.#allow(isStarved ? WINDOW : free);
  }

  #came(image, time) {
    if (this.#rewind) {
      this.#rewind.came(image, time);
      return;
    }
    const facts = this.#facts.get(time) ?? { end: time, gapBefore: false };
    this.#facts.delete(time);
    this.#decoded += 1;
    const now = this.#clock();
    if (this.#asked.way === 'goto' && this.#ready.filter((one) => one.time > now).length >= LATER) {
      image.close();
      return;
    }
    this.#ready.push({ image, time, ...facts });
    while (this.#ready[1]?.time <= now) this.#ready.shift().image.close();
  }

  #failed(problem, isFinal) {
    this.#setUp = null;
    if (isFinal) {
      this.#problem = { ...problem, isFinal };
      this.#request = 0;
      this.#changed();
    } else if (this.#asked) this.#ask(this.#asked);
  }

  // ---------- what the session does with every repaint

  /** Draws what belongs to the time `now`. `rate`: how fast the clock runs, 0 when it stands. */
  tick(now, rate) {
    if (this.#rewind) this.#tickBack(now);
    else this.#tickForward(now);
    this.#beside.tick(now, rate);
    if (this.#request) this.#feed();
    if (this.#asked && this.#asked.way !== 'goto') {
      const isGap = this.gap(now) !== null && !(this.isAtEnd && this.#shown);
      // Before the first picture nothing is known yet, so it stays as it was.
      if (isGap || this.#shown) this.#setGap(isGap);
    }
    this.#tell();
  }

  #tickForward(now) {
    const isGoto = this.#asked?.way === 'goto';
    const [first] = this.#ready;
    if (!first) return;
    if (isGoto && !this.#isDone && this.#ready.length < 2 && first.time <= now) {
      if (this.#isInterim || performance.now() - this.#askedAt < SOON) return;
      this.#isInterim = true;
      this.#face.draw(first.image, { keep: true });
      this.#changed();
      return;
    }
    let wanted = null;
    while (this.#ready[0]?.time <= now) {
      wanted?.image.close();
      wanted = this.#ready.shift();
    }
    // The recording begins just after the time: its first picture is the nearest there is.
    if (!wanted && isGoto && this.#isDone && !this.#shown) wanted = this.#ready.shift();
    if (wanted) this.#draw(wanted);
  }

  #tickBack(now) {
    const picture = this.#rewind.at(now);
    if (!picture || picture === this.#shown) return;
    this.#face.draw(picture.image, { keep: true });
    this.#nowShown(picture);
  }

  #draw(picture) {
    this.#face.draw(picture.image);
    this.#nowShown(picture);
  }

  #nowShown(picture) {
    const isFirst = this.#shown === null;
    this.#shown = picture;
    if (this.#asked.way === 'goto') this.#isInGap = false;
    if (isFirst) this.#changed();
    if (this.#isTold) return;
    this.#isTold = true;
    this.#connection.send({ do: 'shown', track: this.track, ms: Math.round(performance.now() - this.#askedAt) });
  }

  #setGap(on) {
    if (this.#isInGap === on) return;
    this.#isInGap = on;
    this.#changed();
  }

  /** Whether the reader sees that a jump takes longer. It changes with every picture, so it is looked at here. */
  #tell() {
    const said = this.#noteText();
    if (said === this.#said) return;
    this.#said = said;
    this.#changed();
  }

  #noteText() {
    if (this.#asked?.way !== 'goto' || this.isSettled || performance.now() - this.#askedAt < TELL) return '';
    if (!this.#decoded || !this.#expected) return t('archive.reading');
    return t('archive.decoding', { n: number(Math.min(this.#decoded, this.#expected)), of: number(this.#expected) });
  }

  // ---------- what the session has to know

  /** It takes part: a camera without a connection or with a problem holds up nobody. */
  get isActive() { return this.#isUp && !this.#problem && !!this.#asked; }

  /** The answer of a jump is on the canvas, or there is none. */
  get isSettled() { return !this.isActive || this.#shown !== null || (this.#isDone && !this.#ready.length); }

  /** The clock may start as far as this camera is concerned. */
  get isReady() {
    return !this.isActive || this.#shown !== null || this.#ready.length > 0 || this.isAtEnd || (this.#rewind?.hasPictures ?? false);
  }

  /** Nothing more follows in this direction. */
  get isAtEnd() {
    if (this.#rewind) return this.#rewind.isDone && (!this.#rewind.hasPictures || this.#rewind.isLast(this.#shown));
    return this.#isDone && !this.#ready.length;
  }

  /** The clock is ahead of what was decoded by more than `most`, though the frames are here. */
  isBehind(now, most) {
    return !this.#rewind && this.#queue.length > 0 && this.#shown !== null && !this.#ready.length && now - this.#shown.end > most;
  }

  /** The time of the next picture in a direction, or null while it is not here. */
  next(isBack, now) {
    if (isBack) return this.#rewind?.before(this.#shown?.time ?? now) ?? null;
    return this.#ready.find((one) => one.time > now)?.time ?? null;
  }

  /** Where the recordings go on when there are none at `now`: a time, or infinity when there are no more. Null: there are. */
  gap(now) {
    if (this.#rewind) {
      if (this.isAtEnd && (!this.#shown || now <= this.#shown.time)) return -Infinity;
      return this.#rewind.gap(now, { worth: WORTH, long: LONG });
    }
    const isOver = !this.#shown || now >= this.#shown.end;
    if (!isOver) return null;
    const [next] = this.#ready;
    if (!next) return this.isAtEnd ? Infinity : null;
    // Start points alone are far apart anyway.
    const isGap = next.gapBefore || !this.#shown || (!this.#asked.keys && next.time - this.#shown.end > LONG);
    return isGap && next.time - now > WORTH ? next.time : null;
  }

  get marks() { return {}; }

  /** What the face shows. */
  get view() {
    const retry = () => {
      this.#problem = null;
      if (this.#isUp && this.#asked) this.#ask(this.#asked);
      else this.#connection.retry();
      this.#changed();
    };
    if (this.#problem) return problemState(this.#problem, { retry });
    if (!this.#isUp) return awayState(this.#face, this.#down, this.#wasUp || this.#down.againAt, retry);
    if (this.#isInGap) {
      const reason = this.#gap?.reason;
      return { shows: 'card', icon: 'info', title: t('archive.gap'), text: reason ? t(`archive.gap.${reason}`) : '' };
    }
    if (this.#face.hasPicture) return { shows: 'pic', note: this.#said };
    return { shows: 'wait', text: this.#said || t('archive.reading') };
  }

  stop() {
    this.#forget();
    this.#decoder.close();
    this.#beside.stop();
    this.#connection.remove(this);
  }
}

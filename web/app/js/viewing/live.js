// The live picture of one camera: asks for its stream, decodes it and draws the newest picture.
import { t } from '../../../js/lang.js';
import { Decoder } from './decoder.js';
import { awayState, problemState } from './face.js';
import { ageText } from './times.js';
import { VIDEO } from './wire.js';

/** So many frames may wait in the decoder; with more it goes on at the next start point. */
const QUEUE = 8;
/** The widths that are asked for, so that a small change of a cell does not start another stream. */
const WIDTHS = [480, 640, 960, 1280, 1920, 3840];
/** A cell that changed its size asks for another stream once it has rested for this long. */
const RESTS = 700;
/** The phases of a stream in which no picture can be expected at once (`Phase` of the recording server). */
const NOT_YET = ['idle', 'preparing', 'ready', 'starting', 'waiting', 'unusable'];

const stepOf = (width) => WIDTHS.find((step) => step >= width) ?? WIDTHS.at(-1);

/** The step a camera is in, in words. One the page does not know is only "connecting". */
function stepText(step) {
  const key = `view.step.${step ?? 'connect'}`;
  const text = t(key);
  return text === key ? t('view.step.connect') : text;
}

export class LivePlayer {
  #connection;
  #face;
  #sensor;
  #changed;
  #decoder = new Decoder({ picture: (image, time) => this.#came(image, time), failed: (problem, isFinal) => this.#failed(problem, isFinal) });
  #isUp = false;
  #wasUp = false;
  #down = { problem: null, againAt: null };
  #request = 0;
  #config = null;
  #state = {};
  #againAt = null;
  #problem = null;
  /** The newest picture, for the next repaint. */
  #next = null;
  #repaint = 0;
  /** The times of pictures that are only decoded, and of the last known one. */
  #hidden = new Set();
  #knownAt = null;
  #isLive = false;
  #begun = performance.now();
  #isTold = false;
  #width;
  #rest = null;
  #isPaused = false;
  /** The recording server is to say several times a second what moves. */
  #isWatching = false;
  #beside;

  /** `changed()` runs when `view` is another one. `beside`: takes sound and metadata, optional. */
  constructor({ camera, connection, face, changed, beside = null }) {
    this.#beside = beside;
    beside?.start(true, () => this.#sendWish());
    this.#connection = connection;
    this.#face = face;
    this.#sensor = camera.id;
    this.#changed = changed;
    this.#width = stepOf(face.width);
    connection.add(this);
  }

  up() {
    this.#isUp = true;
    this.#wasUp = true;
    this.#problem = null;
    if (this.#face.width) this.#width = stepOf(this.#face.width * this.#face.zoom);
    this.#begin();
  }

  down(how) {
    this.#isUp = false;
    this.#down = how;
    this.#isLive = false;
    this.#cut();
    this.#changed();
  }

  #begin() {
    if (this.#isPaused) return;
    this.#cut();
    this.#state = {};
    this.#request = this.#connection.request();
    this.#connection.send({ do: 'open', track: this.track, sensor: this.#sensor, stream: 'auto', width: this.#width });
    this.#beside?.opened();
    if (this.#beside?.wish) this.#sendWish();
    if (this.#isWatching) this.#sendWatch();
    this.#connection.send({ do: 'live', req: this.#request, tracks: [this.track] });
    this.#changed();
  }

  #sendWish() {
    const { sound = false, metadata = false } = this.#beside.wish ?? {};
    if (!this.#isPaused) this.#connection.send({ do: 'parts', tracks: [this.track], sound, metadata });
  }

  #sendWatch() {
    this.#connection.send({ do: 'motion', tracks: [this.track], on: this.#isWatching });
  }

  /** Asks for what moves, several times a second. It comes to `motion(message)`, which whoever asks brings along. */
  watch(on) {
    if (on === this.#isWatching) return;
    this.#isWatching = on;
    if (this.#isUp && !this.#isPaused) this.#sendWatch();
  }

  /** The cell has another size. */
  resize(width) {
    clearTimeout(this.#rest);
    this.#rest = setTimeout(() => {
      if (stepOf(width) === this.#width) return;
      this.#width = stepOf(width);
      if (this.#isUp) this.#begin();
    }, RESTS);
  }

  /** Nobody sees the page: the camera need not send. */
  pause(on) {
    if (on === this.#isPaused) return;
    this.#isPaused = on;
    if (on) {
      this.#connection.send({ do: 'stop', tracks: [this.track] });
      this.#isLive = false;
      this.#cut();
    } else if (this.#isUp) this.#begin();
  }

  config(message) {
    if (this.#beside?.hears(message)) return;
    this.#config = message.config;
    this.#problem = null;
    this.#decoder.configure(message);
  }

  parts(message) {
    this.#beside?.parts(message);
  }

  state(message) {
    this.#beside?.state(message);
    this.#state = message;
    this.#againAt = message.again_in ? Date.now() + message.again_in * 1000 : null;
    if (NOT_YET.includes(message.phase)) this.#isLive = false;
    this.#changed();
  }

  error(message) {
    if (this.#beside?.hears(message)) return;
    this.#problem = message.error;
    this.#isLive = false;
    this.#changed();
  }

  /** The stream was removed or switched off. */
  end() {
    this.#isLive = false;
    this.#changed();
  }

  frame(frame) {
    if (frame.request !== this.#request) return;
    if (frame.kind !== VIDEO) {
      this.#beside?.frame(frame);
      return;
    }
    if (frame.config !== this.#config) return;
    if (this.#decoder.queued > QUEUE && !frame.decodeOnly) {
      if (!frame.start) {
        this.#decoder.needsStart = true;
        return;
      }
      this.#decoder.reset();
      this.#hidden.clear();
    }
    if (frame.decodeOnly) this.#hidden.add(frame.time);
    if (frame.lastKnown) this.#knownAt = frame.time;
    this.#decoder.put(frame);
    // Nothing follows it for a while, and a decoder may keep back its last picture until something does.
    if (frame.lastKnown) this.#decoder.flush();
  }

  #came(image, time) {
    if (this.#hidden.delete(time)) {
      image.close();
      return;
    }
    this.#next?.image.close();
    this.#next = { image, time };
    this.#repaint ||= requestAnimationFrame(() => this.#draw());
  }

  #draw() {
    this.#repaint = 0;
    const { image, time } = this.#next;
    this.#next = null;
    this.#face.draw(image);
    if (time === this.#knownAt) {
      this.#changed();
      return;
    }
    this.#knownAt = null;
    this.#beside?.shown(time);
    if (!this.#isTold) this.#connection.send({ do: 'shown', track: this.track, ms: Math.round(performance.now() - this.#begun) });
    this.#isTold = true;
    if (this.#isLive) return;
    this.#isLive = true;
    this.#changed();
  }

  #failed(problem, isFinal) {
    if (!isFinal) return;
    this.#problem = problem;
    this.#isLive = false;
    this.#connection.send({ do: 'stop', tracks: [this.track] });
    this.#changed();
  }

  /** Nothing that is still on its way is drawn. */
  #cut() {
    cancelAnimationFrame(this.#repaint);
    this.#repaint = 0;
    this.#next?.image.close();
    this.#next = null;
    this.#hidden.clear();
    this.#knownAt = null;
    this.#decoder.reset();
    this.#beside?.begin();
  }

  #retry = () => {
    this.#problem = null;
    if (this.#isUp) this.#begin();
    else this.#connection.retry();
  };

  /** How sensitive the camera is to motion, from 1 to 100; null while the recording server does not say. */
  get sensitivity() {
    const threshold = this.#state.motion?.threshold;
    return Number.isFinite(threshold) ? 100 - threshold : null;
  }

  /** What the face shows. */
  get view() {
    if (this.#problem) return problemState(this.#problem, { retry: this.#retry });
    if (!this.#isUp) return awayState(this.#face, this.#down, this.#wasUp || this.#down.againAt, this.#retry);
    const { phase, step, error } = this.#state;
    // Only other settings help, and with them the stream begins by itself.
    if (error && phase === 'unusable') return problemState(error);
    if (error) return problemState(error, { againAt: this.#againAt, retry: this.#retry });
    if (this.#isLive) return { shows: 'pic' };
    if (this.#face.hasPicture && this.#knownAt) return { shows: 'pic', dim: t('view.last_known', { age: ageText(Date.now() - this.#knownAt / 1000) }) };
    const text = stepText(phase === 'starting' ? 'first_frame' : step);
    return this.#face.hasPicture ? { shows: 'pic', dim: text } : { shows: 'wait', text };
  }

  stop() {
    clearTimeout(this.#rest);
    this.#cut();
    this.#decoder.close();
    this.#beside?.stop();
    this.#connection.remove(this);
  }
}

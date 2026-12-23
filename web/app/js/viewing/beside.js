// What there is of a camera beside its video: sound and the objects its analytics sees. It keeps what the reader
// switched on, also when the stream is opened anew or the cell goes from live to the archive.
import { errorText, t } from '../../../js/lang.js';
import { Objects } from './objects.js';
import { Sound } from './sound.js';
import { METADATA, SOUND } from './wire.js';

/** The names of the kinds in messages, by their numbers in frames. */
const KINDS = { [SOUND]: 'sound', [METADATA]: 'metadata' };
/** Set-ups that are kept: packets of an older one may still wait. */
const MOST_CONFIGS = 20;
/** After this long without a packet the reader is told. */
const SILENT = 3000;

export class Beside {
  #changed;
  #sound = new Sound((problem) => this.#fail('sound', problem));
  #objects;
  #isOn = { sound: false, metadata: false };
  #since = 0;
  #isLive = true;
  #parts = [];
  #configs = new Map();
  /** Why a kind does not come or cannot be shown. */
  #problems = {};
  /** What the last state said of the sound: packets that were left out, and whether there were new ones. */
  #dropped = 0;
  #isThin = false;
  #rate = 0;
  #ask = null;

  /** `changed()` runs when what `sound` or `objects` say is another. */
  constructor({ face, changed }) {
    this.#objects = new Objects(face);
    this.#changed = changed;
  }

  /** A player begins. `ask()`: it tells the server what is wanted now. */
  start(isLive, ask) {
    this.stop();
    this.#isLive = isLive;
    this.#ask = ask;
  }

  /** The player is over; what was switched on stays so. */
  stop() {
    this.#ask = null;
    this.#parts = [];
    this.#rate = 0;
    this.#isThin = false;
    this.#configs.clear();
    this.begin();
  }

  /** What the server is asked for, or null when nothing is wanted. */
  get wish() { return this.#isOn.sound || this.#isOn.metadata ? { ...this.#isOn } : null; }

  /** Bytes that wait here. */
  get held() { return this.#sound.held + this.#objects.held; }

  // ---------- what the player hears

  /** The stream is opened anew: its set-ups come again. */
  opened() {
    this.#configs.clear();
    this.#dropped = 0;
  }

  /** Another request: what was sent for the one before is of no use. */
  begin() {
    this.#problems = {};
    this.#sound.cut();
    this.#objects.cut();
  }

  parts({ parts }) {
    this.#parts = Array.isArray(parts) ? parts.map(({ kind }) => kind) : [];
    this.#changed();
  }

  /** A `config` or an `error`. Gives false when it is about the video. */
  hears(message) {
    const { kind } = message;
    if (kind !== 'sound' && kind !== 'metadata') return false;
    if (message.error) {
      this.#fail(kind, message.error);
      return true;
    }
    this.#configs.set(message.config, message);
    if (this.#configs.size > MOST_CONFIGS) this.#configs.delete(this.#configs.keys().next().value);
    // The server tries again, so it has got over what was.
    if (this.#problems[kind]) {
      delete this.#problems[kind];
      this.#changed();
    }
    return true;
  }

  /** The state of the live streams. */
  state({ sound, metadata }) {
    const errors = { sound: sound?.error, metadata: metadata?.error };
    for (const kind of ['sound', 'metadata']) {
      const known = this.#problems[kind];
      if (errors[kind]) this.#problems[kind] = { ...errors[kind], isState: true };
      else if (known?.isState) delete this.#problems[kind];
    }
    const dropped = sound?.dropped ?? 0;
    this.#isThin = this.#isOn.sound && dropped > this.#dropped;
    this.#dropped = dropped;
  }

  frame(frame) {
    const kind = KINDS[frame.kind];
    if (!kind || !this.#isOn[kind]) return;
    if (kind === 'metadata') {
      this.#objects.frame(frame);
      return;
    }
    const config = this.#configs.get(frame.config);
    if (config && !this.#problems.sound) this.#sound.frame(frame, config, this.#isLive);
  }

  /** A live picture is on the screen. */
  shown(time) {
    this.#sound.shown(time);
    this.#objects.tick(time, true);
  }

  /** The clock of the recordings, and how fast it runs: 0 when it stands. */
  tick(now, rate) {
    this.#rate = rate;
    this.#sound.tick(now, rate);
    this.#objects.tick(now, false);
  }

  #fail(kind, problem) {
    this.#problems[kind] = problem;
    this.#changed();
  }

  // ---------- what the reader does and sees

  /** Switches "sound" or "metadata". */
  set(kind, on) {
    if (this.#isOn[kind] === on) return;
    this.#isOn[kind] = on;
    delete this.#problems[kind];
    if (kind === 'sound') {
      this.#since = performance.now();
      this.#isThin = false;
      this.#sound.set(on);
    } else this.#objects.set(on);
    this.#ask?.();
    this.#changed();
  }

  /** `{ isThere, isOn, isBad, text }`: whether there is any, whether it is on, and what the button says. */
  get sound() {
    const isOn = this.#isOn.sound;
    const why = isOn ? this.#soundProblem() : null;
    return { isThere: this.#parts.includes('sound'), isOn, isBad: !!why, text: why ?? (isOn ? this.#soundNote() : t('view.sound.on')) };
  }

  #soundProblem() {
    if (this.#problems.sound) return errorText(this.#problems.sound);
    return this.#sound.isBlocked ? errorText({ code: 'view.sound_blocked' }) : null;
  }

  #soundNote() {
    if (!this.#isLive && this.#rate !== 1) return t('view.sound.speed');
    if (performance.now() - Math.max(this.#since, this.#sound.heard) > SILENT) return t('view.sound.silent');
    return t(this.#isThin ? 'view.sound.thin' : 'view.sound.off');
  }

  /** The same for the objects. */
  get objects() {
    const isOn = this.#isOn.metadata;
    const problem = this.#problems.metadata ?? (this.#objects.isBroken ? { code: 'view.objects_unreadable' } : null);
    const why = isOn && problem ? errorText(problem) : null;
    return { isThere: this.#parts.includes('metadata'), isOn, isBad: !!why, text: why ?? t(isOn ? 'view.objects.hide' : 'view.objects.show') };
  }

  /** The cell is gone. */
  end() {
    this.stop();
    this.#sound.set(false);
    this.#objects.set(false);
  }
}

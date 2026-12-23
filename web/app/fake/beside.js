// Sound and metadata of the fake cameras, in step with the clock of the pictures: a tone at the beginning of every
// second, and two objects that walk through the picture. Which camera has what stands below by its number.
import { failure } from '../../tray/fake/data.js';
import { G711 } from '../js/viewing/g711.js';
import { METADATA, SOUND } from '../js/viewing/wire.js';

/** The length of a packet, which is that of a picture (ms). */
const SLOT = 100;
const RATE = 8000;
/** So that no number is one of the pictures. */
const FIRST_CONFIG = 1000;

/** `sound`: the codec; "none" is one no browser has. `fails`: the server cannot give the sound. `broken`: documents nobody can read. */
const HAS = {
  1: { sound: 'ulaw', metadata: true },
  2: { sound: 'alaw' },
  3: { sound: 'none' },
  4: { metadata: true },
  5: { sound: 'ulaw', fails: true },
  6: { metadata: true, broken: true },
  // Those of the scenes with the page of a camera.
  31: { sound: 'ulaw', metadata: true },
  32: { metadata: true },
  33: { sound: 'ulaw', fails: true },
  34: { sound: 'none' },
  35: { metadata: true, broken: true },
};

const packets = new Map();

/** A packet with the tone or without it, as the codec has it. */
function packet(codec, isTone) {
  const key = `${codec} ${isTone}`;
  if (!packets.has(key)) {
    const table = G711[codec] ?? G711.ulaw;
    const byteOf = (sample) => table.reduce((best, value, byte) => (Math.abs(value - sample) < Math.abs(table[best] - sample) ? byte : best), 0);
    packets.set(key, Uint8Array.from({ length: (RATE * SLOT) / 1000 }, (_, at) => byteOf(isTone ? 0.2 * Math.sin((2 * Math.PI * 500 * at) / RATE) : 0)));
  }
  return packets.get(key);
}

function documentAt(time) {
  const box = (id, x, y, wide, high) => `<tt:Object ObjectId="${id}"><tt:Appearance><tt:Shape><tt:BoundingBox left="${x}" top="${y + high}" right="${x + wide}" bottom="${y}"/><tt:CenterOfGravity x="${x + wide / 2}" y="${y + high / 2}"/></tt:Shape></tt:Appearance></tt:Object>`;
  const share = (time % 10_000) / 10_000;
  const at = new Date(time).toISOString();
  return `<?xml version="1.0" encoding="UTF-8"?><tt:MetadataStream xmlns:tt="http://www.onvif.org/ver10/schema"><tt:VideoAnalytics><tt:Frame UtcTime="${at}">${box(1, 2 * share - 1.12, -0.7, 0.25, 0.3)}${box(2, 0.8 - 1.6 * share, 0.3, 0.12, 0.4)}</tt:Frame></tt:VideoAnalytics></tt:MetadataStream>`;
}

export class FakeParts {
  #has;
  #say;
  #frame;
  #isOn = { sound: false, metadata: false };
  #isTold = false;
  #sequence = 0;

  /** `say(message)` and `frame(frame)` send for the track. */
  constructor(number, { say, frame }) {
    this.#has = HAS[number] ?? {};
    this.#say = say;
    this.#frame = frame;
  }

  #configs() {
    for (const kind of ['sound', 'metadata']) if (this.#isOn[kind]) this.#config(kind);
  }

  #config(kind) {
    if (kind === 'metadata') this.#say({ say: 'config', config: FIRST_CONFIG + 1, kind, codec: 'onvif_metadata', description: null });
    else if (this.#has.fails) this.#say({ say: 'error', kind, error: failure('media.sound_codec', 'The sound comes as AAC and cannot be played, because the camera does not say how it is made: set G.711 or another form of AAC for the sound in the camera.') });
    else this.#say({ say: 'config', config: FIRST_CONFIG, kind, codec: this.#has.sound === 'none' ? 'mp4a.40.99' : this.#has.sound, description: null, sample_rate: RATE, channels: 1 });
  }

  /** A request begins. */
  begin() {
    if (!this.#isTold) {
      const parts = [this.#has.sound && { kind: 'sound', codec: null, sample_rate: RATE, channels: 1 }, this.#has.metadata && { kind: 'metadata', codec: 'onvif_metadata', sample_rate: null, channels: null }];
      this.#say({ say: 'parts', parts: parts.filter(Boolean) });
      this.#isTold = true;
    }
    this.#configs();
  }

  want({ sound = false, metadata = false }) {
    const now = { sound: sound && !!this.#has.sound, metadata: metadata && !!this.#has.metadata };
    const before = this.#isOn;
    this.#isOn = now;
    for (const kind of ['sound', 'metadata']) if (now[kind] && !before[kind]) this.#config(kind);
  }

  get told() {
    const of = (kind) => ({ on: this.#isOn[kind], phase: this.#has[kind] ? 'running' : null, error: null, dropped: 0 });
    return { sound: of('sound'), metadata: of('metadata') };
  }

  /** What belongs to the picture of a time. `withSound`: it plays. */
  give(time, withSound = true) {
    const slot = Math.floor(time / SLOT) * SLOT;
    if (this.#isOn.sound && withSound && !this.#has.fails) this.#send(SOUND, slot, packet(this.#has.sound, slot % 1000 === 0), SLOT);
    if (this.#isOn.metadata) this.#send(METADATA, slot, new TextEncoder().encode(this.#has.broken ? '<tt:Metadata' : documentAt(slot)), 0);
  }

  #send(kind, time, data, length) {
    this.#sequence += 1;
    this.#frame({ kind, time: time * 1000, duration: length * 1000, config: kind === SOUND ? FIRST_CONFIG : FIRST_CONFIG + 1, sequence: this.#sequence, data, start: true });
  }
}

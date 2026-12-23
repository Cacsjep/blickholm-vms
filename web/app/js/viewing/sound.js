// The sound of one cell, in step with its picture. Live it follows the pictures by a moment, which hides that
// packets come unevenly; with recordings each piece starts at its time on the clock of the session. All times of
// frames are microseconds, those of the AudioContext seconds.
import { SoundDecoder } from './sound-decoder.js';

const SECOND = 1_000_000;
/** Live, the sound comes so much after the picture. */
const LEAD = 0.15;
/** Live, pieces follow each other without a break until they are this far from their picture. */
const APART = 0.3;
/** The same with recordings, where the times are exact. */
const JOINED = 0.03;
/** The clock of the session made a jump, or went another way than that of the sound card. */
const JUMP = 0.1;
/** Recorded sound is decoded and handed to the sound card so far ahead of the clock. */
const DECODE_AHEAD = 1.5 * SECOND;
const START_AHEAD = 0.5 * SECOND;
/** The upper ends: packets that wait, pieces that are decoded, packets in the decoder. */
const MOST_PACKETS = 20_000;
const MOST_PIECES = 400;
const MOST_DECODING = 50;
/** So long the sound card may take to begin. */
const PATIENCE = 2000;

let shared = null;

/** The one AudioContext of the page. The browser lets it sound because it is made after a press. */
function context() {
  shared ??= new AudioContext();
  return shared;
}

export class Sound {
  #failed;
  #decoder = new SoundDecoder({ context, out: (buffer, time) => this.#came(buffer, time), failed: (problem) => this.#fail(problem) });
  #isOn = false;
  #since = 0;
  #isLive = true;
  /** Packets with recorded sound, `{ frame, config }`, the oldest first, and their bytes. */
  #packets = [];
  #bytes = 0;
  /** Recorded and decoded: `{ time, end, buffer, source }`. */
  #pieces = [];
  /** What plays or will: every source that has to be stopped. */
  #sources = new Set();
  /** Where the last piece ends, on the clock of the AudioContext. */
  #end = 0;
  /** While it plays: the time of the AudioContext at the time 0 of the frames. */
  #zero = null;
  /** The last picture that was shown live: `{ time, at }`. */
  #picture = null;
  /** When the last packet came. */
  heard = 0;

  /** `failed(problem)`: it cannot be heard; it is tried again when it is switched on again. */
  constructor(failed) {
    this.#failed = failed;
  }

  /** Bytes that wait here. */
  get held() { return this.#bytes; }

  /** The browser does not let the page sound. */
  get isBlocked() { return this.#isOn && context().state !== 'running' && performance.now() - this.#since > PATIENCE; }

  set(on) {
    if (on === this.#isOn) return;
    this.#isOn = on;
    this.#since = performance.now();
    this.cut();
    // While it may not sound this never resolves, which `isBlocked` tells.
    if (on) context().resume().catch(() => {});
    else {
      this.#decoder.close();
      context().suspend().catch(() => {});
    }
  }

  frame(frame, config, isLive) {
    if (!this.#isOn || !frame.data.length) return;
    this.heard = performance.now();
    this.#isLive = isLive;
    if (isLive) {
      this.#decoder.put(frame, config);
      return;
    }
    this.#packets.push({ frame, config });
    this.#bytes += frame.data.length;
    if (this.#packets.length > MOST_PACKETS) this.#take();
  }

  /** A live picture is on the screen. */
  shown(time) {
    this.#picture = { time, at: performance.now() };
  }

  /** The time of the clock with recordings, and how fast it runs; there is sound only at the normal speed. */
  tick(now, rate) {
    if (!this.#isOn) return;
    while (this.#packets.length && this.#packets[0].frame.time < now - SECOND / 4) this.#take();
    while (this.#pieces.length && this.#pieces[0].end <= now) this.#pieces.shift();
    if (rate !== 1) {
      if (this.#zero !== null) this.#silence();
      return;
    }
    while (this.#packets.length && this.#packets[0].frame.time < now + DECODE_AHEAD && this.#pieces.length < MOST_PIECES && this.#decoder.queued < MOST_DECODING) {
      const { frame, config } = this.#take();
      this.#decoder.put(frame, config);
    }
    const zero = context().currentTime - now / SECOND;
    if (this.#zero !== null && Math.abs(zero - this.#zero) > JUMP) this.#silence();
    this.#zero ??= zero;
    for (const piece of this.#pieces) if (!piece.source && piece.time < now + START_AHEAD) this.#startAt(piece);
  }

  #take() {
    const packet = this.#packets.shift();
    this.#bytes -= packet.frame.data.length;
    return packet;
  }

  #came(buffer, time) {
    if (!this.#isOn) return;
    if (this.#isLive) this.#playLive(buffer, time);
    else if (this.#pieces.length < MOST_PIECES) this.#pieces.push({ time, end: time + buffer.duration * SECOND, buffer, source: null });
  }

  #playLive(buffer, time) {
    const now = context().currentTime;
    const { time: shown, at } = this.#picture ?? { time, at: performance.now() };
    const ahead = (time - shown) / SECOND - (performance.now() - at) / 1000;
    // Clocks of the camera that do not agree must not make it silent.
    const wanted = now + LEAD + Math.min(0.5, Math.max(0.05 - LEAD, ahead));
    // Too much came at once: a piece is left out until it is near the picture again.
    if (this.#end - wanted > APART) return;
    const start = this.#end > now + 0.01 && wanted - this.#end <= APART ? this.#end : wanted;
    this.#play(buffer, start);
  }

  #startAt(piece) {
    let start = this.#zero + piece.time / SECOND;
    if (Math.abs(start - this.#end) < JOINED) start = this.#end;
    const late = Math.max(0, context().currentTime - start);
    if (late < piece.buffer.duration) piece.source = this.#play(piece.buffer, start + late, late);
  }

  #play(buffer, start, offset = 0) {
    const source = context().createBufferSource();
    source.buffer = buffer;
    source.connect(context().destination);
    source.onended = () => this.#sources.delete(source);
    source.start(start, offset);
    this.#sources.add(source);
    this.#end = start + buffer.duration - offset;
    return source;
  }

  /** Nothing plays; what is decoded stays for when the clock goes on. */
  #silence() {
    for (const source of this.#sources) source.stop();
    this.#sources.clear();
    for (const piece of this.#pieces) piece.source = null;
    this.#zero = null;
    this.#end = 0;
  }

  #fail(problem) {
    this.cut();
    this.#failed(problem);
  }

  /** Forgets everything that was sent. */
  cut() {
    this.#silence();
    this.#decoder.close();
    this.#packets = [];
    this.#bytes = 0;
    this.#pieces = [];
    this.#picture = null;
  }
}

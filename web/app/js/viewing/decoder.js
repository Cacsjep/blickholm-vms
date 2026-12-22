// Decoding the frames of one track with the browser's WebCodecs. The server never encodes, so what the
// browser cannot decode is not shown, and the reader is told why.
import { fromBase64 } from './wire.js';

const JPEG = 'jpeg';
/** Two failures within this time are no accident. */
const TWICE_WITHIN = 10_000;

/** What this browser said about a codec and a size: it does not change while the page is open. */
const answers = new Map();

/** How a stream is decoded here, or null when this browser cannot. */
async function wayFor({ codec, description, width, height }) {
  const way = { codec, codedWidth: width, codedHeight: height, optimizeForLatency: true };
  const key = `${codec} ${width} ${height}`;
  if (!answers.has(key)) {
    // A name the browser does not know is an exception and not a "no".
    answers.set(key, VideoDecoder.isConfigSupported(way).then(({ supported }) => supported, () => false));
  }
  if (!await answers.get(key)) return null;
  return description ? { ...way, description: fromBase64(description) } : way;
}

/** The name of a codec as people know it. */
export function codecName(codec) {
  const known = { avc1: 'H.264', avc3: 'H.264', hvc1: 'H.265', hev1: 'H.265', av01: 'AV1' };
  return known[codec.split('.')[0]] ?? codec;
}

/**
 * `picture(image, time)` gets each picture, a VideoFrame or an ImageBitmap that whoever gets it closes.
 * `failed(problem, isFinal)`: the decoder broke; it goes on with the next start point unless it is final.
 */
export class Decoder {
  #picture;
  #failed;
  #codecs = null;
  #way = null;
  #isJpeg = false;
  /** Another number with every set-up and reset: what is still on its way then is of no use. */
  #turn = 0;
  #ready = Promise.resolve();
  #isReady = false;
  #waiting = [];
  #jpegs = 0;
  #lastJpeg = Promise.resolve();
  #failures = [];
  needsStart = true;

  constructor({ picture, failed }) {
    this.#picture = picture;
    this.#failed = failed;
  }

  /** Frames that were put in and are not decoded yet. */
  get queued() {
    return this.#waiting.length + this.#jpegs + (this.#codecs?.decodeQueueSize ?? 0);
  }

  /** Resolves to whether this browser can decode it. Frames may be put in before. */
  configure(config) {
    this.close();
    const turn = this.#turn;
    this.#ready = this.#setUp(config, turn);
    return this.#ready;
  }

  async #setUp(config, turn) {
    this.#isJpeg = config.codec === JPEG;
    if (!this.#isJpeg) {
      if (!('VideoDecoder' in window)) return this.#refuse({ code: 'view.no_webcodecs' });
      const way = await wayFor(config);
      if (turn !== this.#turn) return false;
      if (!way) return this.#refuse({ code: 'view.codec', values: { codec: codecName(config.codec) } });
      this.#way = way;
      this.#open();
    }
    this.#isReady = true;
    const waiting = this.#waiting;
    this.#waiting = [];
    for (const frame of waiting) this.#decode(frame);
    return true;
  }

  #refuse(problem) {
    this.#waiting = [];
    this.#failed(problem, true);
    return false;
  }

  #open() {
    const codecs = new VideoDecoder({
      output: (image) => {
        if (codecs === this.#codecs) this.#picture(image, image.timestamp);
        else image.close();
      },
      error: (problem) => { if (codecs === this.#codecs) this.#broke(problem); },
    });
    codecs.configure(this.#way);
    this.#codecs = codecs;
    this.needsStart = true;
  }

  #broke({ message }) {
    const now = performance.now();
    this.#failures = [...this.#failures.filter((at) => now - at < TWICE_WITHIN), now];
    const isFinal = this.#failures.length > 1;
    this.#codecs = null;
    if (!isFinal) this.#open();
    this.#failed({ code: 'view.decoder', values: { reason: message } }, isFinal);
  }

  /** Takes a frame, or leaves it out when it cannot be decoded without the ones before it. */
  put(frame) {
    if (this.needsStart && !frame.start) return;
    this.needsStart = false;
    if (this.#isReady) this.#decode(frame);
    else this.#waiting.push(frame);
  }

  #decode({ data, time, duration, start }) {
    if (this.#isJpeg) {
      this.#decodeJpeg(data, time);
      return;
    }
    try {
      this.#codecs?.decode(new EncodedVideoChunk({ type: start ? 'key' : 'delta', timestamp: time, duration, data }));
    } catch (problem) {
      this.#broke(problem);
    }
  }

  #decodeJpeg(data, time) {
    const turn = this.#turn;
    this.#jpegs += 1;
    // One after the other, so they come out in their order.
    this.#lastJpeg = this.#lastJpeg.then(async () => {
      if (turn !== this.#turn) return;
      try {
        const image = await createImageBitmap(new Blob([data], { type: 'image/jpeg' }));
        if (turn === this.#turn) this.#picture(image, time);
        else image.close();
      } catch {
        // A broken picture is left out; the next one stands alone.
      }
      if (turn === this.#turn) this.#jpegs -= 1;
    });
  }

  /** Resolves when every picture came out, also those a decoder keeps back until more follows. What
   *  comes next has to be a start point. */
  async flush() {
    if (!await this.#ready) return;
    if (this.#isJpeg) {
      await this.#lastJpeg;
      return;
    }
    this.needsStart = true;
    try {
      await this.#codecs?.flush();
    } catch {
      // It was reset or broke meanwhile, which is told elsewhere.
    }
  }

  /** Forgets what is on its way and keeps the set-up. */
  reset() {
    this.needsStart = true;
    this.#waiting = [];
    if (!this.#isReady) return;
    this.#turn += 1;
    this.#jpegs = 0;
    if (this.#codecs?.state !== 'configured') return;
    this.#codecs.reset();
    this.#codecs.configure(this.#way);
  }

  close() {
    this.#turn += 1;
    this.#isReady = false;
    this.#waiting = [];
    this.#jpegs = 0;
    this.needsStart = true;
    const codecs = this.#codecs;
    this.#codecs = null;
    if (codecs && codecs.state !== 'closed') codecs.close();
  }
}

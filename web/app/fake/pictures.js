// Pictures without a camera: a clock on a canvas, encoded in the browser as H.264, so they go the whole
// way of real ones. A browser that cannot encode H.264 gets them as JPEG.
export const RATE = 10;
const SIZE = { width: 960, height: 540 };
const CODEC = 'avc1.42001f';
const WAY = { codec: CODEC, ...SIZE, framerate: RATE, bitrate: 1_500_000, latencyMode: 'realtime', avc: { format: 'avc' } };

let canEncode = null;

/** Whether the browser encodes H.264; asked once. */
function asked() {
  canEncode ??= 'VideoEncoder' in window
    ? VideoEncoder.isConfigSupported(WAY).then(({ supported }) => supported, () => false)
    : Promise.resolve(false);
  return canEncode;
}

const toBase64 = (bytes) => btoa(Array.from(new Uint8Array(bytes), (byte) => String.fromCharCode(byte)).join(''));

/** Another colour for each camera, so nobody takes one for another. */
function draw(context, number, time) {
  const { width, height } = SIZE;
  const at = new Date(time);
  context.fillStyle = `hsl(${(number * 47) % 360} 35% 22%)`;
  context.fillRect(0, 0, width, height);
  context.fillStyle = `hsl(${(number * 47) % 360} 45% 45%)`;
  const turn = ((time % 10_000) / 10_000) * width;
  context.fillRect(turn - 60, height * 0.72, 120, 60);
  // One that hardly differs from the ground, the other way: only a high sensitivity sees it change.
  context.fillStyle = `hsl(${(number * 47) % 360} 35% 27%)`;
  context.fillRect(width - turn - 60, height * 0.12, 120, 60);
  context.fillStyle = '#fff';
  context.textAlign = 'center';
  context.font = '600 96px sans-serif';
  context.fillText(at.toLocaleTimeString('de'), width / 2, height / 2);
  context.font = '40px sans-serif';
  context.fillText(`${number} · ${String(at.getMilliseconds()).padStart(3, '0')}`, width / 2, height / 2 + 64);
}

/** Encodes pictures of one camera. `out({ data, time, start })` gets each, `config(message)` the set-up before the first. */
export class Pictures {
  #number;
  #out;
  #config;
  #canvas = new OffscreenCanvas(SIZE.width, SIZE.height);
  #context = this.#canvas.getContext('2d');
  #encoder = null;
  #jpegs = Promise.resolve();
  #isTold = false;
  #isStopped = false;

  constructor(number, { out, config }) {
    this.#number = number;
    this.#out = out;
    this.#config = config;
  }

  async #ready() {
    if (this.#encoder || !await asked() || this.#encoder || this.#isStopped) return;
    this.#encoder = new VideoEncoder({
      output: (chunk, { decoderConfig }) => {
        if (decoderConfig) this.#tell(CODEC, toBase64(decoderConfig.description));
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        this.#out({ data, time: chunk.timestamp / 1000, start: chunk.type === 'key' });
      },
      error: (problem) => console.error(problem),
    });
    this.#encoder.configure(WAY);
  }

  #tell(codec, description = null) {
    if (this.#isTold) return;
    this.#isTold = true;
    this.#config({ kind: 'video', codec, description, ...SIZE });
  }

  /** The picture of a time (milliseconds since 1970). */
  async add(time, start) {
    await this.#ready();
    if (this.#isStopped) return;
    draw(this.#context, this.#number, time);
    if (this.#encoder) {
      const picture = new VideoFrame(this.#canvas, { timestamp: time * 1000, duration: 1_000_000 / RATE });
      this.#encoder.encode(picture, { keyFrame: start });
      picture.close();
      return;
    }
    const blob = this.#canvas.convertToBlob({ type: 'image/jpeg', quality: 0.7 });
    this.#jpegs = this.#jpegs.then(async () => {
      const data = new Uint8Array(await (await blob).arrayBuffer());
      if (this.#isStopped) return;
      this.#tell('jpeg');
      this.#out({ data, time, start: true });
    });
  }

  /** Resolves when every picture came out. The next one has to be a start point. */
  async flush() {
    if (this.#encoder) await this.#encoder.flush().catch(() => {});
    else await this.#jpegs;
  }

  stop() {
    this.#isStopped = true;
    if (this.#encoder && this.#encoder.state !== 'closed') this.#encoder.close();
  }
}

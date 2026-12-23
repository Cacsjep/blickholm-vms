// Decoding the sound of one track: G.711 here, everything else with the browser's WebCodecs.
import { fromBase64 } from './wire.js';
import { G711 } from './g711.js';

/** Packets that wait while the browser is asked whether it knows the codec. */
const MOST_WAITING = 200;

/** The name of a codec as people know it. */
const nameOf = (codec) => ({ mp4a: 'AAC', opus: 'Opus' }[codec.split('.')[0]] ?? codec);

/** The browser takes no other rates and numbers of channels, and what a service says is checked like everything from outside. */
const isPlayable = ({ sample_rate: rate, channels }) => rate >= 8000 && rate <= 96_000 && channels >= 1 && channels <= 8;

export class SoundDecoder {
  #context;
  #out;
  #failed;
  #config = null;
  #table = null;
  #codecs = null;
  #isReady = false;
  #waiting = [];

  /** `context()`: the AudioContext. `out(buffer, time)` gets each AudioBuffer, `failed(problem)` why there are none. */
  constructor({ context, out, failed }) {
    this.#context = context;
    this.#out = out;
    this.#failed = failed;
  }

  /** Packets that were put in and are not decoded yet. */
  get queued() { return this.#waiting.length + (this.#codecs?.decodeQueueSize ?? 0); }

  /** `config`: the message of that name. */
  put(frame, config) {
    if (config !== this.#config) this.#setUp(config);
    if (this.#isReady) this.#decode(frame);
    else if (this.#waiting.length < MOST_WAITING) this.#waiting.push(frame);
  }

  async #setUp(config) {
    this.close();
    this.#config = config;
    if (!isPlayable(config)) {
      this.#refuse();
      return;
    }
    if (Object.hasOwn(G711, config.codec)) this.#table = G711[config.codec];
    else if (!await this.#open(config)) return;
    this.#isReady = true;
    const waiting = this.#waiting;
    this.#waiting = [];
    for (const frame of waiting) this.#decode(frame);
  }

  #refuse() {
    this.#waiting = [];
    this.#failed({ code: 'view.sound_codec', values: { codec: nameOf(this.#config.codec) } });
  }

  async #open(config) {
    if (!('AudioDecoder' in window)) {
      this.#failed({ code: 'view.no_audio_decoder', values: { codec: nameOf(config.codec) } });
      return false;
    }
    const { codec, sample_rate: sampleRate, channels: numberOfChannels, description } = config;
    const way = { codec, sampleRate, numberOfChannels, ...(description && { description: fromBase64(description) }) };
    // A name the browser does not know is an exception and not a "no".
    const isKnown = await AudioDecoder.isConfigSupported(way).then(({ supported }) => supported, () => false);
    if (config !== this.#config) return false;
    if (!isKnown) {
      this.#refuse();
      return false;
    }
    const codecs = new AudioDecoder({
      output: (data) => {
        if (codecs === this.#codecs) this.#came(data);
        data.close();
      },
      error: (problem) => { if (codecs === this.#codecs) this.#broke(problem); },
    });
    codecs.configure(way);
    this.#codecs = codecs;
    return true;
  }

  #broke({ message }) {
    this.close();
    this.#failed({ code: 'view.sound_decoder', values: { reason: message } });
  }

  #decode({ data, time, duration }) {
    if (this.#table) {
      this.#decodeG711(data, time);
      return;
    }
    try {
      this.#codecs?.decode(new EncodedAudioChunk({ type: 'key', timestamp: time, duration, data }));
    } catch (problem) {
      this.#broke(problem);
    }
  }

  #decodeG711(data, time) {
    const { sample_rate: rate, channels } = this.#config;
    const length = Math.floor(data.length / channels);
    if (!length) return;
    const buffer = this.#context().createBuffer(channels, length, rate);
    for (let channel = 0; channel < channels; channel += 1) {
      const samples = buffer.getChannelData(channel);
      for (let at = 0; at < length; at += 1) samples[at] = this.#table[data[at * channels + channel]];
    }
    this.#out(buffer, time);
  }

  #came(data) {
    const buffer = this.#context().createBuffer(data.numberOfChannels, data.numberOfFrames, data.sampleRate);
    for (let planeIndex = 0; planeIndex < data.numberOfChannels; planeIndex += 1) {
      data.copyTo(buffer.getChannelData(planeIndex), { planeIndex, format: 'f32-planar' });
    }
    this.#out(buffer, data.timestamp);
  }

  /** Forgets everything; the next packet sets it up again. */
  close() {
    const codecs = this.#codecs;
    this.#codecs = null;
    this.#config = null;
    this.#table = null;
    this.#isReady = false;
    this.#waiting = [];
    if (codecs && codecs.state !== 'closed') codecs.close();
  }
}

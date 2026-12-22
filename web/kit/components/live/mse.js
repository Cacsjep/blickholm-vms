// Plays the camera's MP4 stream with Media Source. For a page opened with http, where the
// browser allows no WebCodecs: the camera packs the video into pieces of MP4, and they are
// handed to a <video> as they arrive. No library: the browser decodes.

const TYPES = { h264: ['avc1.640028'], h265: ['hvc1.1.6.L120.B0', 'hev1.1.6.L120.B0'] };
const type = (codec) => `video/mp4; codecs="${codec}"`;

/** Whether this browser can play `codec` ("h264", "h265") this way. */
export function canMse(codec = 'h264') {
  return !!globalThis.MediaSource && (TYPES[codec] || []).some((c) => MediaSource.isTypeSupported(type(c)));
}

/** Where `name` (four letters) begins in `bytes`, or -1. */
function find(bytes, name) {
  const [a, b, c, d] = [...name].map((ch) => ch.charCodeAt(0));
  for (let i = 0; i + 3 < bytes.length; i += 1) if (bytes[i] === a && bytes[i + 1] === b && bytes[i + 2] === c && bytes[i + 3] === d) return i;
  return -1;
}

/** The codec a stream names in its first piece, as Media Source wants it; null while it is not there yet. */
export function codecOf(bytes) {
  const avc = find(bytes, 'avcC');
  if (avc >= 0 && avc + 8 <= bytes.length) return 'avc1.' + [5, 6, 7].map((n) => bytes[avc + n].toString(16).padStart(2, '0')).join('');
  if (find(bytes, 'hvcC') >= 0) return find(bytes, 'hev1') >= 0 ? TYPES.h265[1] : TYPES.h265[0];
  return null;
}

/**
 * One stream into one <video>. `on` holds: size(width, height), playing(), stats(object),
 * lost(sentence). `start(url)` begins, `stop()` ends without a word.
 */
export class Mp4Player {
  #video; #on; #abort = null; #timer = 0; #address = '';

  constructor(video, on) {
    this.#video = video;
    this.#on = on;
    video.muted = true;
    video.playsInline = true;
    video.addEventListener('resize', () => { if (video.videoWidth) this.#on.size(video.videoWidth, video.videoHeight); });
    video.addEventListener('playing', () => this.#on.playing());
    video.addEventListener('error', () => { if (this.#abort) this.#end('The browser could not play the video'); });
  }

  stop() {
    this.#abort?.abort();
    this.#abort = null;
    clearInterval(this.#timer);
    if (this.#address) { URL.revokeObjectURL(this.#address); this.#address = ''; this.#video.removeAttribute('src'); this.#video.load(); }
  }

  #end(why) {
    if (!this.#abort) return;
    this.stop();
    this.#on.lost(why);
  }

  async start(url) {
    this.stop();
    const mine = (this.#abort = new AbortController());
    const live = () => this.#abort === mine;
    const video = this.#video;
    const source = new MediaSource();
    video.src = this.#address = URL.createObjectURL(source);
    let buffer = null;
    let waiting = [];
    let bytes = 0;
    let heard = performance.now();
    const pump = () => {
      if (!buffer || buffer.updating || !waiting.length || source.readyState !== 'open') return;
      const all = new Uint8Array(waiting.reduce((n, p) => n + p.length, 0));
      let at = 0;
      for (const p of waiting) { all.set(p, at); at += p.length; }
      waiting = [];
      try { buffer.appendBuffer(all); } catch { this.#end('The browser could not take the video'); }
    };
    let last = { at: performance.now(), frames: 0, bytes: 0 };
    this.#timer = setInterval(() => {
      if (!live()) return;
      const now = performance.now();
      if (now - heard > 6000) return this.#end('The camera sent no video');
      if (!buffer || !video.buffered.length) return undefined;
      const end = video.buffered.end(video.buffered.length - 1);
      const behind = end - video.currentTime;
      // Stay at the newest picture: jump when far behind, hurry a little when a bit behind.
      if (behind > 1.5 || behind < 0) video.currentTime = Math.max(0, end - 0.2);
      video.playbackRate = behind > 0.5 ? 1.1 : 1;
      if (video.paused) video.play().catch(() => {});
      // What was shown long ago is given back.
      if (!buffer.updating && video.currentTime - video.buffered.start(0) > 20) { try { buffer.remove(0, video.currentTime - 8); } catch { /* next time */ } }
      const q = video.getVideoPlaybackQuality?.() || { totalVideoFrames: 0, droppedVideoFrames: 0 };
      const seconds = (now - last.at) / 1000;
      if (seconds >= 0.9) {
        this.#on.stats({ fps: Math.round((q.totalVideoFrames - last.frames) / seconds * 10) / 10, kbps: Math.round((bytes - last.bytes) * 8 / 1000 / seconds), dropped: q.droppedVideoFrames, delayMs: Math.max(0, Math.round(behind * 1000)), width: video.videoWidth, height: video.videoHeight });
        last = { at: now, frames: q.totalVideoFrames, bytes };
      }
      return undefined;
    }, 500);
    try {
      await new Promise((ok) => source.addEventListener('sourceopen', ok, { once: true }));
      const answer = await fetch(url, { cache: 'no-store', signal: mine.signal });
      if (!answer.ok || !answer.body) return this.#end(answer.status === 401 || answer.status === 403 ? 'Your user may not see this video' : `The camera answered ${answer.status}`);
      const reader = answer.body.getReader();
      let first = new Uint8Array(0);
      for (;;) {
        const { value, done } = await reader.read();
        if (!live()) return undefined;
        if (done) return this.#end('The camera ended the video');
        heard = performance.now();
        bytes += value.length;
        if (buffer) { waiting.push(value); pump(); continue; }
        // The first piece says which codec it is; nothing can be handed over before.
        const more = new Uint8Array(first.length + value.length);
        more.set(first); more.set(value, first.length);
        first = more;
        const codec = codecOf(first);
        if (!codec) {
          if (first.length > 1 << 20) return this.#end('The camera sent no video this browser knows');
          continue;
        }
        if (!MediaSource.isTypeSupported(type(codec))) return this.#end('This browser cannot play the video of the camera');
        buffer = source.addSourceBuffer(type(codec));
        buffer.addEventListener('updateend', pump);
        buffer.addEventListener('error', () => this.#end('The browser could not read the video'));
        waiting.push(first);
        pump();
        video.play().catch(() => {});
      }
    } catch (e) {
      if (live()) this.#end('The camera could not be reached');
    }
    return undefined;
  }
}

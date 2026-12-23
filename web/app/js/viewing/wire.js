// The form of the media connection (docs/architecture/recording.md, section 8): the 32 bytes before each
// frame, big-endian, and the times in the messages. Plain functions, no page.

const HEADER = 32;
export const VIDEO = 1;
export const SOUND = 2;
export const METADATA = 3;

/** The bits of the second byte. */
const FLAGS = { start: 1, decodeOnly: 2, lastKnown: 4, gapBefore: 8, lossBefore: 16, last: 32 };

/**
 * One binary message, or null when it is none: `{ kind, start, decodeOnly, lastKnown, gapBefore,
 * lossBefore, last, track, request, time, duration, config, sequence, data }`. `time` and `duration`
 * are microseconds; a time of our century fits a number exactly.
 */
export function readFrame(buffer) {
  if (buffer.byteLength <= HEADER) return null;
  const view = new DataView(buffer);
  if (view.getUint32(24) !== buffer.byteLength - HEADER) return null;
  const bits = view.getUint8(1);
  const flags = Object.fromEntries(Object.entries(FLAGS).map(([name, bit]) => [name, (bits & bit) !== 0]));
  return {
    kind: view.getUint8(0),
    ...flags,
    track: view.getUint16(2),
    request: view.getUint32(4),
    time: Number(view.getBigInt64(8)),
    duration: view.getUint32(16),
    config: view.getUint32(20),
    sequence: view.getUint32(28),
    data: new Uint8Array(buffer, HEADER),
  };
}

/** The other way round, for the fake recording server. */
export function writeFrame({ kind = VIDEO, track, request, time, duration, config, sequence, data, ...flags }) {
  const bytes = new Uint8Array(HEADER + data.length);
  const view = new DataView(bytes.buffer);
  view.setUint8(0, kind);
  view.setUint8(1, Object.entries(FLAGS).reduce((bits, [name, bit]) => (flags[name] ? bits | bit : bits), 0));
  view.setUint16(2, track);
  view.setUint32(4, request);
  view.setBigInt64(8, BigInt(time));
  view.setUint32(16, duration);
  view.setUint32(20, config);
  view.setUint32(24, data.length);
  view.setUint32(28, sequence);
  bytes.set(data, HEADER);
  return bytes.buffer;
}

/** Milliseconds since 1970 as the messages write a time. */
export const stamp = (ms) => new Date(ms).toISOString();

export const fromBase64 = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));

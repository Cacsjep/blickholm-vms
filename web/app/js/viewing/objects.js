// The objects that the analytics of the camera sees: the frames round them, read from the ONVIF documents
// that come beside the video, and drawn over the picture they belong to.

const SECOND = 1_000_000;
/** What a document says is true for so long, unless another one comes. */
const VALID = 2 * SECOND;
/** Live, a document waits no longer than this (ms) for the picture with its time. */
const PATIENCE = 1000;
/** The upper ends: bytes of a document, objects in it, documents that wait. */
const LARGEST = 256 * 1024;
const MOST_OBJECTS = 200;
const MOST_WAITING = 5000;
/** So many documents are looked through for one with a frame: others tell only events. */
const LOOKED_AT = 10;
/** A picture may be shown a little before the document of the same moment. */
const NEAR = SECOND / 20;

const inside = (el, name) => [...el.getElementsByTagNameNS('*', name)];
const child = (el, name) => [...el.children].find((one) => one.localName === name);
const figures = (el, names) => names.map((name) => Number.parseFloat(el?.getAttribute(name)));

/** What a `Transformation` does to a point: a function of `[x, y]`. */
function moved(el) {
  const given = child(el, 'Transformation');
  const [tx, ty] = figures(given && child(given, 'Translate'), ['x', 'y']).map((one) => (Number.isFinite(one) ? one : 0));
  const [sx, sy] = figures(given && child(given, 'Scale'), ['x', 'y']).map((one) => (Number.isFinite(one) ? one : 1));
  return ([x, y]) => [x * sx + tx, y * sy + ty];
}

function boxOf(object, inFrame) {
  const appearance = child(object, 'Appearance');
  const [box] = appearance ? inside(appearance, 'BoundingBox') : [];
  if (!box) return null;
  const [left, top, right, bottom] = figures(box, ['left', 'top', 'right', 'bottom']);
  const own = moved(appearance);
  // From -1 to 1 with y up, as ONVIF has it, to 0 to 1 with y down.
  const [[x1, y1], [x2, y2]] = [[left, top], [right, bottom]].map((point) => inFrame(own(point))).map(([x, y]) => [(x + 1) / 2, (1 - y) / 2]);
  const [x, y, width, height] = [Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1)];
  return [x, y, width, height].every(Number.isFinite) ? { x, y, width, height } : null;
}

/** The boxes of a document as shares of the picture; null when it tells nothing about objects. Fails when it cannot be read. */
export function boxesOf(bytes) {
  const text = bytes.length <= LARGEST ? new TextDecoder().decode(bytes) : '';
  // A document of ours needs no definitions of its own, and those could make it grow without end.
  if (!text || text.includes('<!DOCTYPE')) throw new Error('unreadable');
  const doc = new DOMParser().parseFromString(text, 'application/xml');
  if (doc.getElementsByTagName('parsererror').length) throw new Error('unreadable');
  const frame = inside(doc, 'Frame').at(-1);
  if (!frame) return null;
  const inFrame = moved(frame);
  return [...frame.children].filter((one) => one.localName === 'Object').slice(0, MOST_OBJECTS).map((one) => boxOf(one, inFrame)).filter(Boolean);
}

export class Objects {
  #face;
  #isOn = false;
  /** `{ time, came, data }`, the oldest first, and their bytes. */
  #waiting = [];
  #bytes = 0;
  /** Until when the boxes that are drawn are true, or null without any. */
  #until = null;
  /** The last document could not be read. */
  isBroken = false;

  constructor(face) {
    this.#face = face;
  }

  /** Bytes that wait here. */
  get held() { return this.#bytes; }

  set(on) {
    this.#isOn = on;
    this.cut();
  }

  frame({ time, data }) {
    if (!this.#isOn) return;
    this.#waiting.push({ time, came: performance.now(), data });
    this.#bytes += data.length;
    if (this.#waiting.length > MOST_WAITING) this.#take();
  }

  /** Draws what belongs to the picture of the time `now`. */
  tick(now, isLive) {
    if (!this.#isOn) return;
    const isDue = ({ time, came }) => time <= now + NEAR || (isLive && performance.now() - came > PATIENCE);
    const due = [];
    while (this.#waiting.length && isDue(this.#waiting[0])) {
      due.push(this.#take());
      if (due.length > LOOKED_AT) due.shift();
    }
    // The newest that tells about objects counts; the ones before it are over.
    while (due.length) {
      const { time, data } = due.pop();
      const boxes = this.#read(data);
      if (!boxes) continue;
      this.#until = (isLive ? now : time) + VALID;
      this.#face.boxes(boxes);
      break;
    }
    if (this.#until !== null && now > this.#until) this.#clear();
  }

  #read(data) {
    try {
      const boxes = boxesOf(data);
      this.isBroken = false;
      return boxes;
    } catch {
      this.isBroken = true;
      return null;
    }
  }

  #take() {
    const one = this.#waiting.shift();
    this.#bytes -= one.data.length;
    return one;
  }

  #clear() {
    this.#until = null;
    this.#face.boxes([]);
  }

  /** Forgets everything that was sent. */
  cut() {
    this.#waiting = [];
    this.#bytes = 0;
    this.isBroken = false;
    this.#clear();
  }
}

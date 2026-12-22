// Playing backward: a group of pictures is decoded forward, its last pictures are kept and shown in reverse,
// then it is decoded again up to the ones before those. The groups come newest first. Times are microseconds.

/** So many pictures are kept at once. */
const KEPT = 48;
/** With fewer than this left the next ones are decoded. */
const FEW = 24;

export class Rewind {
  #decoder;
  #face;
  #setUp;
  #freed;
  /** The frames of each group in the order they are decoded, the newest group first. */
  #groups = [];
  /** Pictures are wanted from before this time. */
  #limit;
  #keys;
  /** The picture that was shown before the present one, which is the one after it. */
  #later = null;
  /** `{ image, time, end, gapBefore }`, the oldest first. */
  #pictures = [];
  /** The pictures of the group that is being decoded, by their time, and what makes them. */
  #wanted = new Map();
  #making = [];
  #isBusy = false;
  #isStopped = false;
  /** There is nothing before the pictures that are here. */
  isDone = false;

  /**
   * `keys`: only start points come. `setUp(config)` gives the decoder the set-up of that number and resolves to whether it can decode.
   * `freed(bytes)`: so much is no longer held.
   */
  constructor({ decoder, from, keys, face, setUp, freed }) {
    this.#decoder = decoder;
    this.#face = face;
    this.#setUp = setUp;
    this.#freed = freed;
    this.#limit = from + 1;
    this.#keys = keys;
  }

  get hasPictures() { return this.#pictures.length > 0; }

  /** It cannot go on until the rest of a group is here. */
  get isWaiting() { return !this.#isBusy && this.#groups.length < 2 && this.#pictures.length < FEW; }

  add(frame) {
    if (frame.start || !this.#groups.length) this.#groups.push([]);
    this.#groups.at(-1).push(frame);
  }

  /** Decodes what is needed next. `isWhole`: no frame follows. */
  async work(isWhole) {
    if (this.#isBusy || this.#isStopped || this.#pictures.length >= FEW) return;
    const [group] = this.#groups;
    if (!group) {
      this.isDone = isWhole;
      return;
    }
    // A group is whole when the next one has begun.
    if (this.#groups.length < 2 && !isWhole) return;
    const wanted = group.filter((frame) => frame.time < this.#limit).sort((a, b) => a.time - b.time);
    const now = wanted.slice(-KEPT);
    this.#isBusy = true;
    if (now.length) await this.#decode(group, now);
    if (this.#isStopped) return;
    this.#isBusy = false;
    if (now.length) this.#limit = now[0].time;
    if (wanted.length > KEPT) return;
    this.#groups.shift();
    this.#freed(group.reduce((sum, frame) => sum + frame.data.length, 0));
  }

  async #decode(group, now) {
    if (!await this.#setUp(group[0].config) || this.#isStopped) return;
    this.#wanted = new Map(now.map((frame) => [frame.time, { end: frame.time + frame.duration, gapBefore: frame.gapBefore }]));
    this.#making = [];
    const last = group.findLastIndex((frame) => this.#wanted.has(frame.time));
    for (const frame of group.slice(0, last + 1)) this.#decoder.put(frame);
    await this.#decoder.flush();
    const made = (await Promise.all(this.#making)).filter(Boolean).sort((a, b) => a.time - b.time);
    if (this.#isStopped) for (const { image } of made) image.close();
    else this.#pictures.unshift(...made);
  }

  /** A picture came out of the decoder. It is copied, because a decoder has only few to lend. */
  came(image, time) {
    const facts = this.#wanted.get(time);
    if (!facts) {
      image.close();
      return;
    }
    this.#wanted.delete(time);
    const width = image.displayWidth ?? image.width;
    const resizeWidth = Math.max(2, Math.min(width, Math.round((this.#face.width || width) * this.#face.zoom)));
    this.#making.push(createImageBitmap(image, { resizeWidth, resizeQuality: 'medium' })
      .then((copy) => ({ image: copy, time, ...facts }), () => null)
      .finally(() => image.close()));
  }

  /** The picture of the time `now`. Those after it are given back. */
  at(now) {
    while (this.#pictures.at(-1)?.time > now) {
      this.#later = this.#pictures.pop();
      this.#later.image.close();
    }
    return this.#pictures.at(-1) ?? null;
  }

  /** The time of the picture before `time`, or null while it is not here. */
  before(time) {
    return this.#pictures.findLast((one) => one.time < time)?.time ?? null;
  }

  isLast(picture) {
    return this.#pictures.length === 1 && this.#pictures[0] === picture;
  }

  /** The end of the recording before `now`, when there is a gap between and it is `worth` going over; else null. */
  gap(now, { worth, long }) {
    const last = this.#pictures.at(-1);
    if (!last || now - last.end <= worth) return null;
    const isGap = this.#later?.gapBefore || (!this.#keys && (!this.#later || this.#later.time - last.end > long));
    return isGap ? last.end - 1 : null;
  }

  stop() {
    this.#isStopped = true;
    for (const { image } of this.#pictures) image.close();
    this.#pictures = [];
    this.#groups = [];
  }
}

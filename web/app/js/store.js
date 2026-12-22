// The system as the server showed it last. One place asks; the tree and the open view are told.
import { read } from './act.js';
import { each, Things } from './things.js';

const EVERY = 5_000;
const LIMIT = 10_000;

/**
 * `state.system`: the last answer of `system.show`; `state.failure`: why there was none just
 * now; `state.at`: when the last one came, in milliseconds; `state.things`: the devices and
 * cameras that were read so far. `state.system.cameras` are those cameras as a plain list.
 */
export class Store extends EventTarget {
  things = new Things(() => this.#putCameras());
  state = { system: null, failure: null, at: null, things: this.things };
  /** The cameras that are read before anything is shown. */
  #first;
  /** What `system.show` itself says of cameras. */
  #given = [];
  #asking = null;
  #timer = null;
  #changes = 0;
  #stopped = false;

  /** `cameras`: the ids of those that the page needs from the start. */
  constructor(cameras = []) {
    super();
    this.#first = cameras;
  }

  start() {
    document.addEventListener('visibilitychange', this.#wake);
    this.#round();
  }

  stop() {
    this.#stopped = true;
    clearTimeout(this.#timer);
    document.removeEventListener('visibilitychange', this.#wake);
  }

  /** Asks now. Two callers at the same time share one request. */
  refresh() {
    this.#asking ??= this.#ask().finally(() => { this.#asking = null; });
    return this.#asking;
  }

  /** Puts changed servers in their places at once, without waiting for the next answer. `now`: by id
   *  the server as it is now, or null when it is gone. */
  change(now) {
    this.#edit((servers) => servers.map((one) => (now.has(one.id) ? now.get(one.id) : one)).filter(Boolean));
  }

  #wake = () => {
    clearTimeout(this.#timer);
    if (!document.hidden) this.#round();
  };

  async #round() {
    await this.refresh();
    if (!this.#stopped) await this.things.round();
    clearTimeout(this.#timer);
    if (!document.hidden && !this.#stopped) this.#timer = setTimeout(() => this.#round(), EVERY);
  }

  async #ask() {
    let next;
    let before;
    do {
      // An answer from before a change would show the old state for a moment, so it is asked again.
      before = this.#changes;
      try {
        next = { ...this.state, system: await read('system.show', { limit: LIMIT }), failure: null, at: Date.now() };
        await this.#readFirst(next.system);
      } catch (failure) {
        next = { ...this.state, failure };
      }
    } while (before !== this.#changes && !this.#stopped);
    if (this.#stopped) return;
    if (next.system !== this.state.system) {
      this.#given = next.system.cameras ?? [];
      next.system = this.#withCameras(next.system);
    }
    this.state = next;
    this.#tell();
  }

  /** What the viewing area shows has to be known when it is drawn. A camera that cannot be read is left out. */
  async #readFirst({ cameras = [] }) {
    const missing = this.#first.filter((id) => !cameras.some((camera) => camera.id === id));
    this.#first = [];
    await each(missing, (id) => this.things.learn(id).catch(() => {}));
  }

  #withCameras(system) {
    const known = this.things.cameras();
    const ids = new Set(known.map(({ id }) => id));
    return { ...system, cameras: [...known, ...this.#given.filter(({ id }) => !ids.has(id))] };
  }

  #putCameras() {
    const { system } = this.state;
    if (!system || this.#stopped) return;
    this.state = { ...this.state, system: this.#withCameras(system) };
    this.#tell();
  }

  #edit(change) {
    const { system } = this.state;
    if (!system) return;
    this.#changes += 1;
    this.state = { ...this.state, system: { ...system, servers: change(system.servers) } };
    this.#tell();
  }

  #tell() {
    this.dispatchEvent(new Event('change'));
  }
}

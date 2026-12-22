// The system as the server showed it last. One place asks; the tree and the open view are told.
import { ask } from './ask.js';

const EVERY = 5_000;
const LIMIT = 10_000;

/**
 * `state.system`: the last answer of `GET /api/system`; `state.failure`: why there was none just
 * now; `state.at`: when the last one came, in milliseconds.
 */
export class Store extends EventTarget {
  state = { system: null, failure: null, at: null };
  #asking = null;
  #timer = null;
  #changes = 0;
  #stopped = false;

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

  /** Puts a changed registration in its place at once, without waiting for the next answer. */
  put(server) {
    this.#edit((servers) => servers.map((one) => (one.id === server.id ? server : one)));
  }

  remove(id) {
    this.#edit((servers) => servers.filter((one) => one.id !== id));
  }

  #wake = () => {
    clearTimeout(this.#timer);
    if (!document.hidden) this.#round();
  };

  async #round() {
    await this.refresh();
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
        next = { system: await ask('GET', '/api/system', undefined, { limit: LIMIT }), failure: null, at: Date.now() };
      } catch (failure) {
        next = { ...this.state, failure };
      }
    } while (before !== this.#changes && !this.#stopped);
    if (this.#stopped) return;
    this.state = next;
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

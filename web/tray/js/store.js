// How the service is right now. One place asks; the head and the open page are told.
import { call } from '../../js/api.js';

const EVERY = 2_000;
const LIMIT = 5_000;

/** `state`: the last `status`, and the `failure` when the service did not give one just now. */
export class Store extends EventTarget {
  state = { status: null, failure: null };
  /** Set while the window follows a restart, so that a missing service is no surprise. */
  restarting = false;
  #asking = null;
  #timer = null;

  /** Asks now and resolves to the new state. Two callers at the same time share one request. */
  refresh() {
    this.#asking ??= this.#ask().finally(() => { this.#asking = null; });
    return this.#asking;
  }

  setRestarting(on) {
    this.restarting = on;
    this.#tell();
  }

  /** Asks again and again while the window is visible. */
  start() {
    document.addEventListener('visibilitychange', () => {
      clearTimeout(this.#timer);
      if (!document.hidden) this.#round();
    });
    this.#timer = setTimeout(() => this.#round(), EVERY);
  }

  async #round() {
    await this.refresh();
    clearTimeout(this.#timer);
    if (!document.hidden) this.#timer = setTimeout(() => this.#round(), EVERY);
  }

  async #ask() {
    try {
      const status = await call('GET', '/local/status', undefined, { limit: LIMIT });
      this.state = { status, failure: null };
    } catch (failure) {
      this.state = { status: this.state.status, failure };
    }
    this.#tell();
    return this.state;
  }

  #tell() {
    this.dispatchEvent(new Event('change'));
  }
}

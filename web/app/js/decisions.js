// What is being done with recording servers right now, and how it ended. It outlives the view it
// was started from, so whoever comes back still sees it.
import { ask, isSignedOut } from './ask.js';

/** So many requests of one action for several servers run at the same time. */
const AT_ONCE = 4;

/** An entry: `{ action, stage, from, problem }`. `action`: accept, refuse or remove. `stage`:
 *  queued, doing, done or failed. `from`: the state the server had before. */
export class Decisions extends EventTarget {
  #store;
  #entries = new Map();

  constructor(store) {
    super();
    this.#store = store;
  }

  of(id) { return this.#entries.get(id); }

  isBusy(id) { return ['queued', 'doing'].includes(this.of(id)?.stage); }

  /** Forgets what has ended: the reader went on to something else. Whoever calls it draws again. */
  settle() {
    for (const id of [...this.#entries.keys()]) if (!this.isBusy(id)) this.#entries.delete(id);
  }

  /** Resolves to whether it worked. */
  async run(server, action) {
    if (this.of(server.id)?.stage === 'doing') return false;
    const from = this.of(server.id)?.from ?? server.state;
    const set = (stage, problem) => {
      this.#entries.set(server.id, { action, stage, from, problem });
      this.#tell();
    };
    set('doing');
    try {
      await this.#send(server, action);
    } catch (problem) {
      if (isSignedOut(problem)) {
        this.#entries.clear();
        return false;
      }
      set('failed', problem);
      // Somebody else decided in the meantime: the list says what is true now.
      if ([404, 409].includes(problem.status)) this.#store.refresh();
      return false;
    }
    set('done');
    return true;
  }

  async runAll(servers, action) {
    const queue = servers.filter((server) => !this.isBusy(server.id));
    for (const server of queue) this.#entries.set(server.id, { action, stage: 'queued', from: server.state });
    this.#tell();
    const work = async () => {
      // After the end of the session the entries are gone, and with them the rest of the work.
      while (queue.length) {
        const server = queue.shift();
        if (this.of(server.id)) await this.run(server, action);
      }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, work));
  }

  async #send({ id }, action) {
    const path = `/api/servers/${encodeURIComponent(id)}`;
    if (action === 'remove') {
      await ask('DELETE', path);
      this.#store.remove(id);
    } else {
      this.#store.put(await ask('POST', `${path}/${action}`));
    }
  }

  #tell() {
    this.dispatchEvent(new Event('change'));
  }
}

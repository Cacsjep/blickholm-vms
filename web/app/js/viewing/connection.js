// The media connection: one WebSocket for each recording server, at the management server, which passes
// the bytes on. It carries numbered tracks, one for each cell, and comes back by itself after it broke.
import { ask, isSignedOut } from '../ask.js';
import { readFrame } from './wire.js';

/** Seconds until the next try, longer after each one that failed. */
const PAUSES = [1, 2, 5, 10, 15, 30];
/** The recording server says something at least every 5 s, so this long without a word is a broken connection. */
const SILENCE = 15_000;
const LOOK_EVERY = 5_000;
const LAST_TRACK = 0xffff;
/** A service closed the connection itself; the reason is the code of its error. */
const REFUSED = 4000;
/** What the recording server says about a track, each the name of a method of its handler. */
const WORDS = ['config', 'parts', 'position', 'state', 'motion', 'error', 'end'];

let makeSocket = (path) => new WebSocket(`${location.protocol === 'http:' ? 'ws' : 'wss'}://${location.host}${path}`);

/** Every media connection is made by `fn(path)`, which gives something like a WebSocket. For fake data. */
export function setMediaSocket(fn) {
  makeSocket = fn;
}

/**
 * A handler has `up()` and `down({ problem, againAt })` for the connection, `frame(frame)` for each frame
 * and a method for each of WORDS. It gets its number as `track`. `problem`: why the server refused the
 * whole connection, or null; `againAt`: when the next try is, in milliseconds since 1970, or null while one runs.
 */
export class Connection {
  #path;
  #socket = null;
  #isOpen = false;
  #handlers = new Map();
  #lastTrack = 0;
  #lastRequest = 0;
  #tries = 0;
  #timer = null;
  #look = null;
  #heard = 0;
  #refusal = null;
  #down = { problem: null, againAt: null };
  #ended = false;

  constructor(server) {
    this.#path = `/api/media/session?server=${encodeURIComponent(server)}`;
    this.#look = setInterval(() => this.#listen(), LOOK_EVERY);
    this.#connect();
  }

  get isOpen() { return this.#isOpen; }

  add(handler) {
    do this.#lastTrack = (this.#lastTrack % LAST_TRACK) + 1; while (this.#handlers.has(this.#lastTrack));
    handler.track = this.#lastTrack;
    this.#handlers.set(handler.track, handler);
    if (this.#isOpen) handler.up();
    else handler.down(this.#down);
  }

  remove(handler) {
    if (!this.#handlers.delete(handler.track)) return;
    this.send({ do: 'stop', tracks: [handler.track] });
  }

  /** The number of a new request. Frames carry it, so those of an older one are known. */
  request() {
    this.#lastRequest += 1;
    return this.#lastRequest;
  }

  send(message) {
    if (this.#isOpen) this.#socket.send(JSON.stringify(message));
  }

  /** Somebody does not want to wait for the next try. */
  retry() {
    if (!this.#socket && !this.#ended) this.#connect();
  }

  stop() {
    this.#ended = true;
    clearTimeout(this.#timer);
    clearInterval(this.#look);
    this.#handlers.clear();
    this.#leave();
  }

  #connect() {
    clearTimeout(this.#timer);
    this.#refusal = null;
    this.#down = { ...this.#down, againAt: null };
    const socket = makeSocket(this.#path);
    this.#socket = socket;
    this.#heard = performance.now();
    socket.binaryType = 'arraybuffer';
    const own = (work) => (event) => { if (socket === this.#socket) work(event); };
    socket.onopen = own(() => {
      this.#isOpen = true;
      // On the direct way the ticket goes here, before everything else: { do: 'ticket', ticket }.
      for (const handler of [...this.#handlers.values()]) handler.up();
    });
    socket.onmessage = own(({ data }) => this.#hear(data));
    socket.onclose = own(({ code, reason }) => {
      if (code === REFUSED && reason) this.#refusal ??= { code: reason };
      this.#lost();
    });
  }

  #hear(data) {
    this.#heard = performance.now();
    this.#tries = 0;
    if (typeof data !== 'string') {
      const frame = readFrame(data);
      if (frame) this.#handlers.get(frame.track)?.frame(frame);
      return;
    }
    let message;
    try {
      message = JSON.parse(data);
    } catch {
      return;
    }
    // Without a track it is about the whole connection, and may come from the management server.
    if (message.track === undefined && message.error) {
      this.#refusal = message.error;
      this.#lost();
    } else if (WORDS.includes(message.say)) {
      this.#handlers.get(message.track)?.[message.say]?.(message);
    }
  }

  #listen() {
    if (this.#isOpen && this.#handlers.size && performance.now() - this.#heard > SILENCE) this.#lost();
  }

  #leave() {
    const socket = this.#socket;
    this.#socket = null;
    this.#isOpen = false;
    socket?.close();
  }

  #lost() {
    this.#leave();
    // Not all pages at the same moment, when a server comes back that many had lost.
    const pause = PAUSES[Math.min(this.#tries, PAUSES.length - 1)] * 1000 * (0.8 + Math.random() * 0.4);
    this.#tries += 1;
    this.#down = { problem: this.#refusal, againAt: Date.now() + pause };
    for (const handler of [...this.#handlers.values()]) handler.down(this.#down);
    this.#timer = setTimeout(() => this.#again(), pause);
  }

  /** A browser does not say why a WebSocket was refused. When the session ended, asking for it leads to the sign-in. */
  async #again() {
    try {
      await ask('GET', '/api/session');
    } catch (problem) {
      if (isSignedOut(problem)) return;
    }
    this.retry();
  }
}

/** The connections of a page, made when the first camera of a server is shown and kept until `stop`. */
export class Connections {
  #all = new Map();

  of(server) {
    if (!this.#all.has(server)) this.#all.set(server, new Connection(server));
    return this.#all.get(server);
  }

  stop() {
    for (const one of this.#all.values()) one.stop();
    this.#all.clear();
  }
}

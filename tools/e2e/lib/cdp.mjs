// Chrome: finding it, starting it without a window, and speaking the DevTools protocol with it.
import { existsSync, readdirSync } from 'node:fs';
import { mkdir } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { devtoolsAddress, ended, start, stop } from './processes.mjs';
import { Failure } from './wait.mjs';

const CALL_LIMIT = 15_000;
/** So many protocol messages are kept for the report of a failure. */
const TRACED = 20;

const PLACES = {
  win32: ['PROGRAMFILES', 'PROGRAMFILES(X86)', 'LOCALAPPDATA'].map((name) => process.env[name]).filter(Boolean)
    .flatMap((base) => [['Google', 'Chrome', 'Application', 'chrome.exe'], ['Chromium', 'Application', 'chrome.exe'], ['Microsoft', 'Edge', 'Application', 'msedge.exe']].map((rest) => path.join(base, ...rest)))
    // Edge speaks the same protocol, but only when there is nothing else.
    .sort((a, b) => a.endsWith('msedge.exe') - b.endsWith('msedge.exe')),
  linux: ['/usr/bin/google-chrome', '/usr/bin/google-chrome-stable', '/opt/google/chrome/chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser', '/snap/bin/chromium'],
};

/** Folders of Puppeteer and Playwright that may hold a `chrome-headless-shell`. */
const SHELLS = [
  path.join(os.homedir(), '.cache', 'puppeteer', 'chrome-headless-shell'),
  process.platform === 'win32' ? path.join(process.env.LOCALAPPDATA ?? '', 'ms-playwright') : path.join(os.homedir(), '.cache', 'ms-playwright'),
];

/**
 * The newest `chrome-headless-shell`, or none. It is taken before Chrome, because the services ask
 * every caller for a certificate: Chrome then waits for a person to choose one as soon as the user
 * has any, also without a window, and the headless shell goes on without one.
 */
function headlessShell() {
  const inside = (folder) => {
    try { return readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map(({ name }) => name); } catch { return []; }
  };
  const file = process.platform === 'win32' ? 'chrome-headless-shell.exe' : 'chrome-headless-shell';
  const newestFirst = (a, b) => b.localeCompare(a, 'en', { numeric: true });
  return SHELLS.flatMap((base) => inside(base).sort(newestFirst)
    .flatMap((version) => inside(path.join(base, version)).map((system) => path.join(base, version, system, file))))
    .find((place) => existsSync(place));
}

export function findChrome() {
  const given = process.env.BH_E2E_CHROME;
  const found = (given ? [given] : [headlessShell(), ...PLACES[process.platform] ?? []].filter(Boolean)).find((place) => existsSync(place));
  if (!found) throw new Failure('Chrome to be installed', given ? `BH_E2E_CHROME names ${given}, which is not there` : 'it is in none of the usual places', 'Set BH_E2E_CHROME to the path of chrome-headless-shell, Chrome, Chromium or Edge.');
  return found;
}

/** Starts Chrome with a profile of its own in `folder`. Gives the connection to it. `started`
 *  gets the program at once, for the report when no connection comes about. */
export async function startChrome(program, folder, { keep, defer, started }) {
  const profile = path.join(folder, 'profile');
  await mkdir(profile, { recursive: true });
  const args = ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--ignore-certificate-errors', '--window-size=1280,800',
    '--lang=en-US', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update', '--disable-sync', '--disable-extensions'];
  // Chrome refuses to run as root with its sandbox.
  if (process.getuid?.() === 0) args.push('--no-sandbox');
  const chrome = start('Chrome', program, [...args, 'about:blank'], { log: path.join(folder, 'chrome.out'), detached: keep });
  started(chrome);
  let browser = null;
  defer('Chrome', async () => {
    // Asked first, so that all of its processes end and let go of the profile.
    await browser?.send('Browser.close').catch(() => {});
    if (!browser || !await ended(chrome, 5_000)) await stop(chrome);
  });
  browser = await Connection.open(await devtoolsAddress(chrome, path.join(profile, 'DevToolsActivePort')));
  return browser;
}

/** One WebSocket to the browser. Pages are sessions on it. */
class Connection {
  /** How long a command may take, in milliseconds. */
  limit = CALL_LIMIT;
  /** The last messages, only their names and ids: what they hold may be the password. */
  trace = [];
  #socket;
  #last = 0;
  #open = new Map();
  #listeners = [];

  static open(address) {
    const socket = new WebSocket(address);
    return new Promise((resolve, reject) => {
      const refused = () => reject(new Failure('the DevTools of Chrome to answer', `no connection to ${address}`));
      const late = setTimeout(refused, CALL_LIMIT);
      socket.addEventListener('error', refused, { once: true });
      socket.addEventListener('open', () => {
        clearTimeout(late);
        resolve(new Connection(socket));
      }, { once: true });
    });
  }

  constructor(socket) {
    this.#socket = socket;
    socket.addEventListener('message', ({ data }) => this.#take(JSON.parse(data)));
    socket.addEventListener('close', () => {
      for (const { reject } of this.#open.values()) reject(new Failure('Chrome to go on running', 'the connection to it was closed'));
      this.#open.clear();
    });
  }

  /** The parameters are never part of an error: they may hold the password. */
  send(method, params = {}, sessionId = undefined) {
    const { limit } = this;
    if (this.#socket.readyState !== WebSocket.OPEN) return Promise.reject(new Failure('Chrome to go on running', 'the connection to it is closed'));
    const id = ++this.#last;
    return new Promise((resolve, reject) => {
      const late = setTimeout(() => this.#settle(id, 'reject', new Error(`Chrome did not answer ${method} within ${limit / 1000} s`)), limit);
      this.#note(`sent     ${id} ${method}`);
      this.#open.set(id, { method, late, resolve, reject });
      this.#socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }

  /** What Chrome has open, as lines: asked over HTTP, so also when the socket gets no answers. */
  async targets() {
    const response = await fetch(`http://${new URL(this.#socket.url).host}/json/list`, { signal: AbortSignal.timeout(3_000) });
    return (await response.json()).map(({ type, title, url }) => `${type} "${title}" ${url}`);
  }

  /** `listener(method, params, sessionId)` hears every event. */
  listen(listener) {
    this.#listeners.push(listener);
  }

  close() {
    this.#socket.close();
  }

  #note(line) {
    this.trace.push(line);
    if (this.trace.length > TRACED) this.trace.shift();
  }

  #take({ id, result, error, method, params, sessionId }) {
    this.#note(id === undefined ? `received event ${method}` : `received ${id} ${this.#open.get(id)?.method ?? '(too late)'}${error ? ', refused' : ''}`);
    if (id === undefined) for (const listener of this.#listeners) listener(method, params, sessionId);
    else if (error) this.#settle(id, 'reject', new Error(`Chrome refused ${this.#open.get(id)?.method}: ${error.message}`));
    else this.#settle(id, 'resolve', result);
  }

  #settle(id, how, what) {
    const call = this.#open.get(id);
    if (!call) return;
    this.#open.delete(id);
    clearTimeout(call.late);
    call[how](what);
  }
}

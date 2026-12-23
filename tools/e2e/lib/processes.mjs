// Programs: running one to its end, starting one that stays, stopping it, and finding a free port.
import { execFile, spawn } from 'node:child_process';
import { closeSync, openSync, readFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { Failure, stopping, until } from './wait.mjs';

const isWindows = process.platform === 'win32';

/**
 * Runs a program to its end and never throws: `{ code, missing, stdout, stderr }`. `code` is null
 * when the program could not run or was cut off. `cleaning`: it also runs after Ctrl+C.
 */
export function exec(program, args, { limit = 30_000, env = process.env, cleaning = false } = {}) {
  const signal = cleaning ? undefined : stopping.signal;
  return new Promise((resolve) => {
    execFile(program, args, { timeout: limit, env, signal, maxBuffer: 16 * 1024 * 1024, windowsHide: true }, (problem, stdout, stderr) => {
      let code = 0;
      if (problem) code = typeof problem.code === 'number' ? problem.code : null;
      const why = problem?.killed ? `it did not end within ${limit / 1000} s` : problem?.message;
      resolve({ code, missing: problem?.code === 'ENOENT', stdout, stderr: stderr.trim() || why || '' });
    });
  });
}

/**
 * Starts a program that stays. Its output goes to the file `log`, so that it can outlive this one.
 * `detached`: it does. `input`: it has a standard input that stays open, `child.stdin`.
 */
export function start(name, program, args, { log, env = process.env, detached = false, input = false }) {
  const out = openSync(log, 'w');
  const child = spawn(program, args, { env, detached, stdio: [input ? 'pipe' : 'ignore', out, out], windowsHide: true });
  closeSync(out);
  const running = { name, child, log, ended: null };
  child.on('error', (problem) => { running.ended = problem.message; });
  child.on('exit', (code, signal) => { running.ended = `it ended with ${signal ?? `exit code ${code}`}`; });
  // It may end first; that is told by `ended`.
  child.stdin?.on('error', () => {});
  if (detached) child.unref();
  return running;
}

export function output({ log }) {
  try { return readFileSync(log, 'utf8'); } catch { return ''; }
}

export const lastLines = (running, most = 15) => output(running).trimEnd().split(/\r?\n/).slice(-most);

export function mustRun(running) {
  if (running.ended) throw new Failure(`${running.name} to run`, `${running.ended}: ${lastLines(running, 3).join(' | ')}`);
}

/** Ends a program and those it started. On Linux it gets time to end by itself. */
export async function stop(running, { patience = 20_000 } = {}) {
  if (running.ended) return;
  const { child } = running;
  if (isWindows) await exec('taskkill', ['/pid', String(child.pid), '/T', '/F'], { cleaning: true });
  else child.kill('SIGTERM');
  if (await ended(running, patience)) return;
  child.kill('SIGKILL');
  if (!await ended(running, 5_000)) throw new Error(`${running.name} (process ${child.pid}) still runs`);
}

/** Resolves to whether it ended within the time. It works after Ctrl+C too, unlike `until`. */
export function ended(running, limit) {
  if (running.ended) return Promise.resolve(true);
  return new Promise((resolve) => {
    const late = setTimeout(() => resolve(false), limit);
    running.child.once('exit', () => {
      clearTimeout(late);
      resolve(true);
    });
  });
}

/** A port nobody uses right now, on every address of this computer as the services take it. */
export function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '0.0.0.0', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** Waits for the address of the DevTools, which Chrome prints and also writes into its folder. */
export function devtoolsAddress(chrome, portFile) {
  return until('Chrome to give the address of its DevTools', 30_000, () => {
    const printed = /DevTools listening on (ws:\/\/\S+)/.exec(output(chrome))?.[1];
    if (printed) return printed;
    mustRun(chrome);
    const [port, path] = readFileSync(portFile, 'utf8').split(/\r?\n/);
    if (!path) throw new Error('no address yet');
    return `ws://127.0.0.1:${port}${path}`;
  });
}

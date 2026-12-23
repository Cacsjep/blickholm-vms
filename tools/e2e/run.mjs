// The real page against the real services, without a person: see README.md beside this file.
import { mkdir, mkdtemp, readdir, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { findChrome, startChrome } from './lib/cdp.mjs';
import { Page } from './lib/page.mjs';
import { lastLines } from './lib/processes.mjs';
import { story } from './lib/story.mjs';
import { System } from './lib/system.mjs';
import { Failure, goOn, stopping } from './lib/wait.mjs';

const USAGE = 'Usage: node tools/e2e/run.mjs [--keep] [--shots <folder>] [--target <build folder>]';
const NODE_NEEDED = 22;
const REPOSITORY = fileURLToPath(new URL('../../', import.meta.url));

/** What has to be undone at the end, the last one first: `{ what, work }`. */
const undo = [];
const defer = (what, work) => undo.push({ what, work });

function options() {
  try {
    const { values } = parseArgs({ options: { keep: { type: 'boolean', default: false }, shots: { type: 'string' }, target: { type: 'string' } } });
    return values;
  } catch (problem) {
    console.error(`${problem.message}\n${USAGE}`);
    return null;
  }
}

async function main() {
  const major = Number(process.versions.node.split('.')[0]);
  if (major < NODE_NEEDED) {
    console.error(`This test needs Node.js ${NODE_NEEDED} or newer, for its built-in WebSocket. This is ${process.versions.node}.`);
    return 1;
  }
  const given = options();
  if (!given) return 64;

  const folder = await mkdtemp(path.join(os.tmpdir(), 'bh-e2e-'));
  const shots = given.shots ? path.resolve(given.shots) : path.join(folder, 'shots');
  const run = { folder, shots, keep: given.keep, page: null, system: null, chrome: null, browser: null, count: 0 };
  let good = false;
  try {
    await mkdir(shots, { recursive: true });
    await test(run, path.resolve(given.target || process.env.CARGO_TARGET_DIR || path.join(REPOSITORY, 'target')));
    good = true;
  } catch (problem) {
    await report(run, problem);
  }
  const isClean = await end(run, good, Boolean(given.shots));
  console.log(good ? 'The test passed.' : 'The test failed.');
  return good && isClean ? 0 : 1;
}

async function test(run, target) {
  const web = path.join(REPOSITORY, 'web');
  const data = path.join(run.folder, 'data');
  await mkdir(data);
  const system = new System({ folder: run.folder, target, data, web, keep: run.keep, defer });
  run.system = system;
  let program;
  await step('look for what is needed', async () => {
    program = findChrome();
    console.log(`    browser   ${program}`);
    await system.check();
  });
  await step('start Postgres', () => system.startPostgres());
  await step('start the management server', () => system.startService('management'));
  await step('start the recording server', () => system.startService('recording'));
  await step('set the database', () => system.setDatabase());
  await step('register the recording server', () => system.setManagement());
  await step('start Chrome', async () => {
    const started = (chrome) => { run.chrome = chrome; };
    run.browser = await startChrome(program, path.join(run.folder, 'chrome'), { keep: run.keep, defer, started });
    run.page = await Page.open(run.browser);
  });
  for (const { name, work } of await story({ page: run.page, system, web })) {
    await step(name, async () => {
      const said = await work();
      await run.page.picture(shot(run, name));
      return said;
    });
  }
}

/** Runs one step and prints how it ended. */
async function step(name, work) {
  goOn();
  const began = Date.now();
  const line = (how, said) => console.log(`${how} ${name}  ${((Date.now() - began) / 1000).toFixed(1)} s${typeof said === 'string' ? `  ${said}` : ''}`);
  let said;
  try {
    said = await work();
  } catch (problem) {
    line('BAD');
    throw problem;
  }
  line('ok ', said);
}

function shot(run, name) {
  run.count += 1;
  return path.join(run.shots, `${String(run.count).padStart(2, '0')}-${name.replaceAll(' ', '-')}.png`);
}

/** Why the test failed, with all that helps to find the cause. */
async function report(run, problem) {
  if (problem instanceof Failure) {
    console.error(`    expected  ${problem.expected}`);
    console.error(`    found     ${problem.found}`);
    if (problem.advice) console.error(`    do        ${problem.advice}`);
  } else {
    console.error(problem);
  }
  if (stopping.signal.aborted) return;
  // Chrome may have stopped answering, so the report does not wait long for each thing.
  if (run.browser) run.browser.limit = 3_000;
  const trace = [...run.browser?.trace ?? []];
  if (run.page) {
    const file = shot(run, 'failed');
    await run.page.describe().then((text) => console.error(`    page      ${text}`), (why) => console.error(`    page      not readable: ${why.message}`));
    await run.page.pictureOfFailure(file).then(() => console.error(`    picture   ${file}`), (why) => console.error(`    picture   none: ${why.message}`));
    console.error(`    console   ${run.page.errors.length ? '' : 'no errors'}`);
    for (const text of run.page.errors) console.error(`      ${text}`);
  }
  if (run.browser) {
    const targets = await run.browser.targets().catch((why) => [`not readable: ${why.message}`]);
    list('what Chrome has open', targets);
    list('last protocol messages', trace);
  }
  for (const running of [...run.system?.running ?? [], run.chrome].filter(Boolean)) list(`last lines of ${running.name}`, lastLines(running));
}

function list(title, lines) {
  console.error(`    ${title}`);
  for (const line of lines) console.error(`      ${line}`);
}

/** Takes away what was made. Resolves to whether nothing is left that should not be. */
async function end(run, good, hasOwnShots) {
  if (run.keep) {
    kept(run);
    return true;
  }
  let isClean = true;
  const attempt = async (what, work) => {
    try {
      await work();
    } catch (problem) {
      isClean = false;
      console.error(`LEFT BEHIND: ${what} (${problem.message})`);
    }
  };
  for (const { what, work } of undo.reverse()) await attempt(what, work);
  run.browser?.close();
  // Windows holds the files of a program for a moment after it has ended.
  const remove = (place) => attempt(place, () => rm(place, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 }));
  const pictures = hasOwnShots ? [] : await readdir(run.shots).catch(() => []);
  if (!good && pictures.length) {
    for (const name of ['data', 'chrome']) await remove(path.join(run.folder, name));
    console.log(`The pictures of this failed run stay in ${run.shots}`);
  } else {
    await remove(run.folder);
    if (hasOwnShots) console.log(`The pictures are in ${run.shots}`);
  }
  return isClean;
}

function kept(run) {
  run.browser?.close();
  const { system, folder } = run;
  const processes = [...system?.running ?? [], run.chrome].filter((one) => one && !one.ended);
  // The port is chosen just before the container is made.
  const container = system?.ports.postgres ? system.container : null;
  console.log(`Kept because of --keep:\n    folder ${folder}`);
  if (container) console.log(`    container ${container}`);
  for (const { name, child } of processes) console.log(`    process ${child.pid}: ${name}`);
  if (system?.ports.management) console.log(`    channel ${system.channel}: bh-ctl and bh-tray of a debug build find it with BH_DEBUG_CHANNEL=${system.channel}`);
  if (system?.ports.management) console.log(`    page https://127.0.0.1:${system.ports.management}/ (the password was never shown and is gone)`);
  console.log(`To end all of it${process.platform === 'win32' ? ' (PowerShell)' : ''}:\n    ${endLine(processes.map(({ child }) => child.pid), container, folder)}`);
}

/** One line for the shell. The pause lets the programs let go of their files. */
function endLine(pids, container, folder) {
  const isWindows = process.platform === 'win32';
  const end = isWindows ? `taskkill /T /F ${pids.map((pid) => `/PID ${pid}`).join(' ')}; Start-Sleep 2` : `kill ${pids.join(' ')}; sleep 2`;
  const remove = isWindows ? `Remove-Item -Recurse -Force '${folder}'` : `rm -rf '${folder}'`;
  return [pids.length && end, container && `docker rm --force --volumes ${container}`, remove].filter(Boolean).join('; ');
}

for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.on(signal, () => {
    if (!stopping.signal.aborted) console.error('Stopped: cleaning up.');
    stopping.abort();
  });
}

process.exitCode = await main();

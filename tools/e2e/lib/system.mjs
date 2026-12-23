// The real services on this computer: a throwaway Postgres in Docker, the management server, the
// recording server, and bh-ctl to talk to them.
import { randomBytes } from 'node:crypto';
import { constants, existsSync } from 'node:fs';
import { access, mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { exec, ended, freePort, mustRun, output, start, stop } from './processes.mjs';
import { Failure, until } from './wait.mjs';

const IMAGE = 'postgres:16-alpine';
/** Marks a container as ours, with the folder of its run as the value: no other one is ever removed. */
const LABEL = 'bh-e2e';
const DATABASE = { name: 'blickholm', user: 'postgres', password: 'test' };
/** The exit code of bh-ctl when no service answers. */
const NO_ANSWER = 3;
/** Where the services open their local channel on Linux. */
const SOCKETS = '/run/blickholm-vms';

/**
 * The simulated camera ends when its standard input closes. One that is kept outlives this program, so another one
 * holds the input open: it starts what its arguments say and ends with it.
 */
const HOLDER = `const [program, ...args] = process.argv.slice(1);
require('node:child_process').spawn(program, args, { stdio: ['pipe', 'inherit', 'inherit'], windowsHide: true }).on('exit', (code) => process.exit(code ?? 1));`;

const isWindows = process.platform === 'win32';
const samePath = (a, b) => path.relative(a, b) === '';

export class System {
  running = [];
  ports = {};
  /** The name of the Postgres container: that of the run's folder is in it, so that each run has its own. */
  container;
  /** The suffix in the names of the local channels: that of this run, so that it never meets another system. */
  channel = `e2e-${randomBytes(4).toString('hex')}`;
  #folder;
  #target;
  #data;
  #web;
  #keep;
  #defer;

  /** `folder`: that of the run, `bh-e2e-<letters>`. `target`: the build folder. `defer(what, work)`: `work` runs at the end. */
  constructor({ folder, target, data, web, keep, defer }) {
    this.#folder = folder;
    this.container = path.basename(folder).replace('bh-e2e-', 'bh-e2e-pg-');
    this.#target = target;
    this.#data = data;
    this.#web = web;
    this.#keep = keep;
    this.#defer = defer;
  }

  /** Everything that can be known to be missing before something is started. */
  async check() {
    for (const name of ['bh-management', 'bh-recording', 'bh-worker', 'bh-ctl', 'bh-sim-device']) {
      await access(this.#program(name)).catch(() => {
        throw new Failure(`the debug build ${this.#program(name)}`, 'no such file', 'Build it: cargo build --locked -p bh-management -p bh-recording -p bh-worker -p bh-ctl -p bh-sim-device. Another build folder is given with --target or CARGO_TARGET_DIR.');
      });
    }
    if (!isWindows) {
      await access(SOCKETS, constants.W_OK).catch(() => {
        throw new Failure(`the folder ${SOCKETS} to be there and writable`, 'it is not', `Make it: sudo install -d -o "$USER" ${SOCKETS}`);
      });
    }
    // Nobody can be on the channel of this run. A build that does not know BH_DEBUG_CHANNEL would ask, and then
    // change, another system of this computer.
    for (const service of ['management', 'recording']) {
      const { code, stderr } = await this.#ctl(service, 'status');
      if (code === null) throw new Failure('bh-ctl to run', stderr);
      if (code !== NO_ANSWER) throw new Failure(`no ${service} server on the channel ${this.channel}`, `bh-ctl ended with exit code ${code}: ${stderr || 'one answers'}`, 'The build may be older than BH_DEBUG_CHANNEL: build it again as README.md says.');
    }
    const docker = await exec('docker', ['version', '--format', '{{.Server.Version}}']);
    if (docker.code !== 0) {
      throw new Failure('Docker to answer', docker.missing ? 'there is no program docker' : docker.stderr, 'Start Docker (Windows: Docker Desktop, Linux: sudo systemctl start docker), wait until "docker version" shows a server, then run this again.');
    }
  }

  async startPostgres() {
    await this.#removeOldContainers();
    if ((await exec('docker', ['image', 'inspect', IMAGE])).code !== 0) console.log(`    the image ${IMAGE} is loaded first, and stays in Docker afterwards`);
    const port = await freePort();
    this.ports.postgres = port;
    this.#defer(`the container ${this.container}`, async () => {
      const { code, stderr } = await removeContainer(this.container, { cleaning: true });
      if (code !== 0 && !/no such container/i.test(stderr)) throw new Error(stderr);
    });
    const made = await exec('docker', ['run', '--detach', '--name', this.container, '--label', `${LABEL}=${this.#folder}`, '--publish', `127.0.0.1:${port}:5432`,
      '--env', `POSTGRES_PASSWORD=${DATABASE.password}`, '--env', `POSTGRES_DB=${DATABASE.name}`, IMAGE], { limit: 300_000 });
    if (made.code !== 0) throw new Failure('the Postgres container to start', made.stderr);
    // Over TCP: while the image sets itself up, its Postgres answers on the Unix socket only.
    await until('Postgres to be ready', 60_000, async () => {
      const { code, stdout, stderr } = await exec('docker', ['exec', this.container, 'pg_isready', '--host', '127.0.0.1', '--username', DATABASE.user]);
      if (code !== 0) throw new Error(stdout.trim() || stderr);
    });
  }

  /** Starts `management` or `recording` on a port of its own and waits for its local channel. */
  async startService(service) {
    const port = await freePort();
    this.ports[service] = port;
    const folder = path.join(this.#data, service);
    await mkdir(folder, { recursive: true });
    await writeFile(path.join(folder, 'settings.json'), JSON.stringify({ port }));
    const env = { ...this.#env(), BH_DATA_DIR: this.#data, BH_WEB_DIR: this.#web, BH_TEST_LOCAL_ADMIN: '1' };
    const running = start(`the ${service} server`, this.#program(`bh-${service}`), [], { env, detached: this.#keep, log: path.join(this.#data, `${service}.out`) });
    this.running.push(running);
    this.#defer(running.name, () => stop(running));
    await until(`${running.name} to answer`, 30_000, async () => {
      mustRun(running);
      const place = await this.ask(service, 'log', 'folder');
      // Before anything is changed: it has to be the one started here that answers.
      if (!samePath(place.folder, path.join(folder, 'log'))) throw new Failure(`${running.name} of this test to answer`, `another one, with its log in ${place.folder}`);
    });
    await this.#partsOk(service, ['listener']);
  }

  /** Starts a camera that does not exist, with this login. Its port is `ports.camera`. */
  async startCamera({ user, password }) {
    const name = 'the simulated camera';
    const program = this.#program('bh-sim-device');
    const args = ['--login', `${user}:${password}`, '--port', '0', '--motion-every', '5'];
    const log = path.join(this.#data, 'camera.out');
    const running = this.#keep
      ? start(name, process.execPath, ['-e', HOLDER, program, ...args], { log, detached: true })
      : start(name, program, args, { log, input: true });
    this.running.push(running);
    this.#defer(name, async () => {
      running.child.stdin?.end();
      if (!await ended(running, 5_000)) await stop(running);
    });
    this.ports.camera = await until(`${name} to say its port`, 15_000, () => {
      const port = /^port (\d+)\r?\n/m.exec(output(running))?.[1];
      if (port) return Number(port);
      mustRun(running);
      throw new Error('it has not said it yet');
    });
  }

  async setDatabase() {
    const { name, user, password } = DATABASE;
    await this.#tell('management', 'database', 'set', '--host', '127.0.0.1', '--port', String(this.ports.postgres), '--name', name, '--user', user, '--password', password);
    await this.#partsOk('management', ['database', 'listener'], { all: true });
  }

  async setManagement() {
    await this.#tell('recording', 'management', 'set', `127.0.0.1:${this.ports.management}`);
    await this.linkIs('pending');
  }

  /** Waits until the recording server says this about its registration. */
  linkIs(wanted) {
    return until(`the recording server to say "${wanted}"`, 30_000, async () => {
      const { state, why } = await this.ask('recording', 'management');
      if (state !== wanted) throw new Error(`it says "${state}"${why ? `: ${why.error}` : ''}`);
    });
  }

  /** The JSON of a good answer; an `Error` with the sentence of bh-ctl for any other. */
  async ask(service, ...words) {
    const { code, stdout, stderr } = await this.#ctl(service, ...words);
    if (code !== 0) throw new Error(`bh-ctl ${service} ${words[0]}: ${stderr} (exit code ${code})`);
    return JSON.parse(stdout);
  }

  /** Like `ask`, for a change: it is not tried again. */
  async #tell(service, ...words) {
    try {
      return await this.ask(service, ...words);
    } catch (problem) {
      throw new Failure(`bh-ctl ${service} ${words[0]} ${words[1]} to work`, problem.message);
    }
  }

  /** `all`: no other part may have a problem or be busy either. */
  #partsOk(service, needed, { all = false } = {}) {
    return until(`the parts of the ${service} server to be in order`, 60_000, async () => {
      // The exit code tells how the parts are, so a code of 1 or 2 is an answer too.
      const { stdout, stderr } = await this.#ctl(service, 'status');
      let parts;
      try { ({ parts } = JSON.parse(stdout)); } catch { throw new Error(stderr); }
      if (!parts) throw new Error(stderr);
      const missing = needed.filter((name) => !parts.some((part) => part.name === name));
      const wrong = parts.filter((part) => part.state !== 'ok' && (all || needed.includes(part.name)));
      const said = [...missing.map((name) => `${name} is not listed`), ...wrong.map(({ name, state, what, why }) => `${name} is ${state}: ${what?.sentence ?? why?.error}`)];
      if (said.length) throw new Error(said.join(' | '));
    });
  }

  #ctl(service, ...words) {
    return exec(this.#program('bh-ctl'), [service, ...words, '--json'], { limit: 60_000, env: this.#env() });
  }

  /** What this program was started with goes on to the services, such as BH_FFMPEG_DIR, which bh-worker reads. */
  #env() {
    return { ...process.env, BH_DEBUG_CHANNEL: this.channel };
  }

  #program(name) {
    return path.join(this.#target, 'debug', isWindows ? `${name}.exe` : name);
  }

  /**
   * Those of runs that were killed, or kept until somebody deleted their folder. A kept system still has its folder.
   * Docker may also hold containers of another system or user, whose folders cannot be seen from here: they stay.
   */
  async #removeOldContainers() {
    const listed = await exec('docker', ['ps', '--all', '--filter', `label=${LABEL}`, '--format', `{{.Names}}\t{{.Label "${LABEL}"}}`]);
    if (listed.code !== 0) throw new Failure('Docker to list the containers of earlier runs', listed.stderr);
    for (const line of listed.stdout.split(/\r?\n/)) {
      const [name, folder] = line.split('\t');
      if (!folder || !samePath(path.dirname(folder), path.dirname(this.#folder)) || existsSync(folder)) continue;
      const removed = await removeContainer(name);
      if (removed.code !== 0) throw new Failure(`the old container ${name} to be removed`, removed.stderr);
    }
  }
}

const removeContainer = (name, options) => exec('docker', ['rm', '--force', '--volumes', name], options);

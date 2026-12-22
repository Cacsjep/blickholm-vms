// A management server that exists only in this page, for `?fake=<scene>`. It answers like the
// routes do and changes what it is told to change, so a whole way can be walked through.
// Try: the password "wrong" at the sign-in; five times, and the attempts are too many.
import { failure } from '../../tray/fake/data.js';
import { SITE } from './data.js';
import { SCENES } from './scenes.js';

const TRIES = 5;
const SHORTEST = 10;

const pause = (time) => new Promise((done) => { setTimeout(done, time); });
const good = (doc, status = 200) => ({ status, doc });
const bad = (status, code, error, values) => ({ status, doc: failure(code, error, values) });

/** What the page starts with, and the `transport` for api.js. `query`: that of the page. */
export function fakeServer(name, query) {
  const scene = Object.hasOwn(SCENES, name) ? SCENES[name] : SCENES['system-waiting'];
  const world = scene.make();
  const step = query.get('step');
  const filled = { name: 'admin', password: 'a quiet green river', again: 'a quiet green river' };
  return {
    start: { ...structuredClone(scene.start), search: query.get('search') ?? undefined, ...(step && { wizard: { step, ...(step === 'summary' ? filled : {}) } }) },
    async transport(method, path, body) {
      await pause(150);
      // A copy, as over the network: the page never holds what the server changes later.
      return structuredClone(await answer(world, method, path, body));
    },
  };
}

const nobody = () => bad(401, 'session.none', 'Nobody is signed in.');

async function answer(world, method, path, body) {
  const open = OPEN[`${method} ${path}`];
  if (open) return open(world, body);
  if (!world.signedIn) return nobody();
  if (method === 'GET' && path === '/api/system') {
    if (!world.expires) return good(world.system);
    Object.assign(world, { expires: false, signedIn: false });
    return nobody();
  }
  const [, id, action] = path.match(/^\/api\/servers\/([^/]+)(?:\/(accept|refuse))?$/) ?? [];
  return id ? decide(world, method, id, action) : bad(404, 'http.not_found', 'There is nothing at this path.');
}

const OPEN = {
  'GET /api/setup': (it) => (it.down ? good(it.down, 503) : good({ needed: it.needsSetup })),
  async 'POST /api/setup'(it, { name, password }) {
    await pause(600);
    if (!it.needsSetup) return bad(409, 'setup.not_needed', 'This system already has a user.');
    if (password.length < SHORTEST) return bad(400, 'user.password_weak', 'The password is too short.');
    Object.assign(it, { needsSetup: false, signedIn: true, user: { ...it.user, name } });
    return good({ user: it.user }, 201);
  },
  'GET /api/session': (it) => (it.signedIn ? good({ user: it.user }) : nobody()),
  async 'POST /api/session'(it, { name, password }) {
    await pause(400);
    if (it.down) return good(it.down, 503);
    if (it.wrong >= TRIES) {
      it.wrong = 0;
      return bad(429, 'session.too_many_attempts', 'Too many attempts.', { seconds: '10' });
    }
    if (password === 'wrong') {
      it.wrong = (it.wrong ?? 0) + 1;
      return bad(401, 'session.wrong_login', 'The name or the password is wrong.');
    }
    Object.assign(it, { signedIn: true, user: { ...it.user, name } });
    return good({ user: it.user });
  },
  'DELETE /api/session': (it) => {
    it.signedIn = false;
    return { status: 204, doc: null };
  },
};

async function decide(world, method, id, action) {
  await pause(700);
  const { system } = world;
  const server = system.servers.find((one) => one.id === id);
  if (!server) return bad(404, 'registration.not_found', 'There is no registration with this id.', { id });
  if (world.failsOnce.delete(id)) return bad(503, 'database.timed_out', 'The database did not answer in time.');
  if (method === 'DELETE') {
    system.servers = system.servers.filter((one) => one !== server);
    return { status: 204, doc: null };
  }
  const state = action === 'accept' ? 'accepted' : 'rejected';
  if (server.state === state) return bad(409, 'registration.already_in_state', `This registration is already ${state}.`, { state });
  Object.assign(server, { state, site: action === 'accept' ? SITE : null });
  return good(server);
}

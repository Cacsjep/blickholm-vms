// The scenes of `?fake=<scene>`: how the server stands, and what the page starts with.
import { failed, failure } from '../../tray/fake/data.js';
import { idOf, server, SITE, world } from './data.js';

const unreachable = () => failure('database.unreachable', 'The database cannot be reached.', { host: '127.0.0.1', port: '5432', reason: 'connection refused' });

/** `change(world)` says how the server stands; `start` is what the page begins with. */
const scene = (change = () => {}, start = {}) => ({
  start,
  make() {
    const it = world();
    change(it);
    return it;
  },
});

const signedOut = (signIn, change = () => {}) => scene((it) => {
  it.signedIn = false;
  change(it);
}, { signIn });

const several = (it) => {
  it.system.servers = [server(1, 'accepted'), server(2, 'pending'), server(3, 'pending'), server(4, 'rejected'), server(5, 'pending'), server(1, 'accepted', 'failover')];
  it.failsOnce.add(idOf(3));
};

const longNames = (it) => {
  several(it);
  it.user.name = 'administrator.with.a.long.name';
  it.system.servers[1].name = 'Aufzeichnungsserver Parkhaus Nordeinfahrt, zweites Untergeschoss, Technikraum hinter der Schrankenanlage';
};

/** Every seventh waits, every eleventh is refused. */
const stateOf = (number) => {
  if (number % 7 === 0) return 'pending';
  return number % 11 ? 'accepted' : 'rejected';
};

export const SCENES = {
  // Any step: `&step=language`, `administrator` or `summary`.
  'setup-needed': scene((it) => {
    it.needsSetup = true;
    it.signedIn = false;
  }),
  signin: signedOut({}),
  'signin-wrong': signedOut({ name: 'admin', problem: failure('session.wrong_login', 'The name or the password is wrong.') }),
  'signin-too-many': signedOut({ name: 'admin', problem: failure('session.too_many_attempts', 'Too many attempts.', { seconds: '30' }) }),
  'signin-database-down': signedOut({}, (it) => { it.down = unreachable(); }),
  'system-empty': scene(),
  'servers-empty': scene(() => {}, { hash: '#/recording/local' }),
  'system-waiting': scene(several),
  'servers-waiting': scene(several, { hash: '#/recording/local' }),
  // Accepting asks for the site.
  'servers-several-sites': scene((it) => {
    several(it);
    it.system.sites.push({ id: idOf(9002), name: 'Nord', parent: SITE }, { id: idOf(9003), name: 'Süd', parent: SITE });
  }, { hash: '#/recording/local' }),
  'system-many': scene((it) => {
    const numbers = Array.from({ length: 300 }, (_, at) => at + 1);
    it.system.servers = [...numbers.map((number) => server(number, stateOf(number))), server(1, 'accepted', 'failover'), server(2, 'pending', 'failover')];
  }, { hash: '#/recording/local' }),
  // Everything that has to give way: the name of the user, the title, the row of buttons.
  'shell-long-names': scene(longNames, { hash: `#/server/${idOf(2)}` }),
  // The side as narrow and as wide as it can be dragged.
  'shell-side-smallest': scene(longNames, { hash: `#/server/${idOf(2)}`, side: 'least' }),
  'shell-side-largest': scene(longNames, { hash: `#/server/${idOf(2)}`, side: 'most' }),
  'server-detail': scene(several, { hash: `#/server/${idOf(2)}` }),
  'server-missing': scene(several, { hash: `#/server/${idOf(999)}` }),
  management: scene(several, { hash: '#/management/local' }),
  'management-problem': scene((it) => {
    const why = unreachable();
    it.system.management.parts = it.system.management.parts.map((part) => (part.name === 'database' ? failed('database', why) : part));
    it.system.servers_error = why;
  }, { hash: '#/management/local' }),
  'session-expired': scene((it) => {
    several(it);
    it.expires = true;
  }, { hash: '#/recording/local' }),
};

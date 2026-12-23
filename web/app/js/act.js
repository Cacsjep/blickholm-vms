// Running the actions of the management server by their names, for one target or for many in one call.
// What runs and how it ended is kept here, so whoever comes back to a view still sees it.
import { ApiFailure } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { count, errorText, t } from '../../js/lang.js';
import { keepsLess } from './storages.js';
import { ask as question, say, sayFailure } from '../../js/ui.js';
import { ask, isSignedOut } from './ask.js';

/** Somebody else was faster, so the list is not what it was. */
const OUTDATED = ['targets.not_found', 'thing.gone', 'registration.not_found', 'registration.already_in_state'];
/** A message names no more different reasons than this; each target shows its own. */
const MOST_REASONS = 3;
/** And a question no more names. */
const MOST_NAMES = 5;

/**
 * What comes before an action: a function of the targets, the state and the inputs that are known already. It
 * resolves to further inputs, or to null when the user does not go on. An action that is not here runs at once.
 */
const BEFORE = {
  'server.accept': async (servers, { system }) => {
    // With one site the service takes that one. Without a list it says itself that one is needed.
    const sites = system?.sites ?? [];
    if (sites.length < 2) return {};
    const site = await askSite(servers, sites);
    return site && { site };
  },
  'server.refuse': (servers) => sure('server.refuse', servers, servers.some((server) => server.state === 'accepted') ? 'accepted' : ''),
  'server.remove': (servers) => sure('server.remove', servers),
  'device.remove': (devices, { things }) => {
    const cameras = devices.length === 1 ? things.sensorsOf(devices[0].id) : [];
    return sure('device.remove', devices, cameras.length ? 'cameras' : '', { cameras: named(cameras) });
  },
  'device.trust': (devices) => sure('device.trust', devices, devices.some(({ state }) => state?.error?.code === 'driver.tls.lost') ? 'lost' : ''),
  'rule.remove': (rules) => sure('rule.remove', rules),
  'storage.set': (storages, state, given) => sure('storage.set', storages, storages.some((storage) => keepsLess(storage, given)) ? 'less' : ''),
};

const label = (name) => t(`action.${name}.label`);

/** The question about one target by its name, about several by their number. */
const title = (name, targets) => (targets.length === 1 ? t(`${name}.ask`, { name: targets[0].name }) : t(`${name}.ask.many`, { n: targets.length }));

/** Names in a sentence, no more than a few of them. */
function named(things) {
  const names = things.slice(0, MOST_NAMES).map(({ name }) => t('page.quote', { text: name }));
  return names.join(', ') + (things.length > MOST_NAMES ? ` ${t('act.and_more', { n: things.length - MOST_NAMES })}` : '');
}

async function sure(name, targets, special = '', values = {}) {
  const parts = [name, 'text', targets.length > 1 ? 'many' : special].filter(Boolean);
  return await question({ title: title(name, targets), text: t(parts.join('.'), values), ok: label(name) }) ? {} : null;
}

/** Resolves to the id of the chosen site, or to null. */
function askSite(servers, sites) {
  const name = 'server.accept';
  return new Promise((done) => {
    const field = t(`action.${name}.site.label`);
    const choice = h('ak-select', { label: field, placeholder: t('site.choose') }, sites.map((site) => h('option', { value: site.id }, site.name)));
    const ok = h('button', { slot: 'foot', class: 'pill primary', type: 'button', disabled: true, 'data-close': 'ok' }, label(name));
    choice.addEventListener('change', () => { ok.disabled = false; });
    const dialog = h('ak-dialog', { label: title(name, servers) },
      h('div', { class: 'row' }, h('span', { class: 'grow' }, field), choice),
      h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': true }, t('action.cancel')), ok);
    dialog.addEventListener('close', (e) => {
      done(e.detail === 'ok' ? choice.value : null);
      setTimeout(() => dialog.remove(), 400); // after it has faded
    });
    document.body.append(dialog);
    dialog.open();
  });
}

/** One call. Resolves to the result of each target; fails when the whole call is refused. */
async function send(name, body, options) {
  const { results } = await ask('POST', `/api/do/${name}`, body, options);
  return results;
}

/** The value of an action that takes no target. Fails also when only its one result failed. */
export async function read(name, options) {
  const [result] = await send(name, {}, options);
  if (result.state === 'failed') throw new ApiFailure(200, result.error);
  return result.value;
}

/** What an action gives for one target, or for none when there is no `id`. Fails also when only its one result failed. */
export async function readOf(name, id, given) {
  const [result] = await send(name, { ...(id && { targets: { ids: [id] } }), with: given });
  if (result.state === 'failed') throw new ApiFailure(200, result.error);
  return result.things ?? result.thing ?? result.value;
}

/** Whether the user may run an action at one place at least. */
export async function offers(name) {
  const { actions } = await ask('GET', '/api/actions');
  return actions.some((one) => one.name === name);
}

/** Makes something new and says so. `id`: what it is made at, if it is made at something. */
export async function make(name, given, id) {
  const made = await readOf(name, id, given);
  say(t(`action.${name}.done`, { name: made.name }));
  return made;
}

/** The results of an action that only reads, one for each of `ids`. */
export const readEach = (name, ids, given) => send(name, { targets: { ids }, with: given });

/** An entry: `{ action, stage, from, problem }`. `stage`: doing, done or failed. `from`: the state the
 *  target had before. */
export class Acts extends EventTarget {
  #store;
  #entries = new Map();
  #stopped = false;

  constructor(store) {
    super();
    this.#store = store;
  }

  /** The user is gone: what still comes back is told to nobody. */
  stop() { this.#stopped = true; }

  of(id) { return this.#entries.get(id); }

  isBusy(id) { return this.of(id)?.stage === 'doing'; }

  /** Forgets what has ended: the reader went on to something else. Whoever calls it draws again. */
  settle() {
    for (const id of [...this.#entries.keys()]) if (!this.isBusy(id)) this.#entries.delete(id);
  }

  /**
   * Asks what has to be asked, then does it to all `targets` in one call, with the inputs `known`. Resolves
   * to whether it worked for all of them, or to null when the user did not go on. `quiet`: only a failure is told.
   */
  async run(name, targets, known = {}, { quiet = false } = {}) {
    const asked = await (BEFORE[name]?.(targets, this.#store.state, known) ?? {});
    const given = asked && { ...known, ...asked };
    const free = targets.filter(({ id }) => !this.isBusy(id));
    if (!given || this.#stopped || !free.length) return null;
    const from = new Map(free.map(({ id, state }) => [id, this.of(id)?.from ?? state]));
    const set = (id, stage, problem) => this.#entries.set(id, { action: name, stage, from: from.get(id), problem });
    for (const { id } of free) set(id, 'doing');
    this.#tell();

    const found = await this.#ask(name, [...from.keys()], given);
    if (this.#stopped) return false;
    const failed = [];
    for (const { id } of free) {
      const { state, error } = found.get(id);
      set(id, state, error);
      if (state === 'failed') failed.push(error);
    }
    const done = [...found].filter(([, { state }]) => state === 'done');
    // What an action gives back is the thing as it is now; one that gives nothing has null.
    if (done.length) this.#take(name, new Map(done.map(([id, { thing }]) => [id, thing ?? null])));
    this.#tell();
    if (failed.some(({ code, whole }) => whole || OUTDATED.includes(code))) this.#store.refresh();
    if (!quiet || failed.length) report(name, free, failed);
    return !failed.length;
  }

  /** The same for the `save` of an editor: resolves to the error, to null when the user did not go on, or to nothing. */
  async save(name, target, given) {
    const done = await this.run(name, [target], given);
    if (done) return undefined;
    return done === null ? null : this.of(target.id)?.problem ?? null;
  }

  /** The same for a button that has no place for an error. Resolves to whether it was done. */
  async press(name, target, given, options) {
    const done = await this.run(name, [target], given, options);
    const { problem } = this.of(target.id) ?? {};
    if (done === false && problem) sayFailure(problem);
    return done === true;
  }

  #take(name, now) {
    const [kind] = name.split('.');
    if (kind === 'server') this.#store.change(now);
    if (kind !== 'device') return;
    for (const [id, device] of now) {
      if (name === 'device.remove') {
        this.#store.things.drop(id);
        continue;
      }
      if (device) this.#store.things.put(kind, device);
      // How it is now is asked for; when that fails, the next round brings it.
      this.#store.things.follow(id).catch(() => {});
    }
  }

  /** The result of every target by its id. A refusal of the whole call counts for each. */
  async #ask(name, ids, given) {
    let results = [];
    let missing = { code: 'web.bad_answer', values: { status: '200' } };
    try {
      results = await send(name, { targets: { ids }, with: given });
    } catch (problem) {
      if (isSignedOut(problem)) this.stop();
      const { code, values, error } = problem;
      missing = { code, values, error };
    }
    const found = new Map(results.map((result) => [result.target, result]));
    return new Map(ids.map((id) => [id, found.get(id) ?? { state: 'failed', error: { ...missing, whole: true } }]));
  }

  #tell() {
    this.dispatchEvent(new Event('change'));
  }
}

/** Why one target failed stands where it is shown, so the message is about success or about many. */
function report(name, targets, failed) {
  if (targets.length === 1) {
    if (!failed.length) say(t(`action.${name}.done`, { name: targets[0].name }));
    return;
  }
  const done = targets.length - failed.length;
  const parts = [`${label(name)}:`, done && count('act.done', done), failed.length && count('act.failed', failed.length)];
  const reasons = [...new Set(failed.map(errorText))].slice(0, MOST_REASONS);
  say([...parts, ...reasons].filter(Boolean).join(' '), failed.length ? 'bad' : 'ok');
}

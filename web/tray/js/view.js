// The one view of the window: every part of the service as a strip that unfolds in place, the
// service itself, its log and the way to the web page.
import { call } from '../../js/api.js';
import { fill, h, setText } from '../../js/dom.js';
import { date, dateTime, partName, t } from '../../js/lang.js';
import * as certificate from './certificate.js';
import * as database from './database.js';
import * as log from './log.js';
import * as management from './management.js';
import * as port from './port.js';
import { Fold } from './fold.js';
import { isNotSet, partBadge, partText } from '../../js/health.js';
import { askRestart } from './restart.js';
import { setupStrip } from './setup.js';
import { caption, failure, group, pill, pocket } from '../../js/ui.js';
import { rightsNote, webPageButton } from './program.js';

/** What a part unfolds to, in the order of the view. A part that is not here has only its state. */
const DETAILS = { management, database, listener: port, certificate };
const ORDER = Object.keys(DETAILS);
/** The dates of the certificate hardly change, so they are read with every so many a status. */
const CERTIFICATE_EVERY = 30;

/** `first`: the strip that is open at the start; without one, the first that needs somebody. */
export function openView(app, first) {
  const folds = new Map();
  let state = app.store.state;
  let expiring = null;
  let round = 0;
  let lost = null;

  /** One strip is open at a time, so there is one form and one thing to do in the view. */
  function toggle(fold) {
    const on = !fold.isOpen;
    for (const other of folds.values()) other.setOpen(false);
    fold.setOpen(on, state);
    setup.setLead(!on);
  }

  const down = h('div');
  const name = h('h1');
  const about = h('p', { class: 'about' });
  const setup = setupStrip(app);
  const parts = group();
  const since = h('span', { class: 'fact' });
  const needed = h('span', { class: 'sub', hidden: true }, t('restart.needed'));
  const restart = pill(t('restart.button'), () => askRestart(app), { disabled: !app.mayChange });
  const logFold = new Fold(t('log.title'), () => log.open(app), toggle);
  folds.set('log', logFold);
  // Only the management server has a page.
  const web = app.kind === 'management' && h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('web.title'))), pocket(webPageButton()));
  const well = h('div', {}, name, about, rightsNote(app), setup.el,
    caption(t('view.parts')), parts,
    caption(t('view.service')),
    group(
      h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('view.running'), ' ', since), needed), pocket(restart)),
      logFold.el, web));

  function paintParts(status) {
    const rank = (part) => (ORDER.includes(part.name) ? ORDER.indexOf(part.name) : ORDER.length);
    const sorted = [...status.parts].sort((a, b) => rank(a) - rank(b));
    for (const [key, fold] of folds) {
      if (key === 'log' || sorted.some((part) => part.name === key)) continue;
      fold.el.remove();
      folds.delete(key);
    }
    sorted.forEach((part, at) => {
      if (!folds.has(part.name)) folds.set(part.name, partStrip(part.name));
      const fold = folds.get(part.name);
      if (parts.children[at] !== fold.el) parts.insertBefore(fold.el, parts.children[at] ?? null);
      fold.show({ reason: partText(part), state: partBadge(part), ...extra(part, status) });
    });
  }

  function partStrip(key) {
    return DETAILS[key] ? new Fold(partName(key), () => DETAILS[key].open(app), toggle) : plainStrip(partName(key));
  }

  function extra(part, status) {
    if (part.name === 'listener') return { fact: String(status.port) };
    if (part.name === 'certificate' && part.state === 'ok' && expiring) {
      return { reason: t('certificate.soon', { when: date(expiring.valid_until) }), state: certificate.validity(expiring) };
    }
    return {};
  }

  async function readCertificate() {
    try {
      const now = await call('GET', '/local/certificate');
      expiring = certificate.validity(now).tone === 'warn' ? now : null;
    } catch {
      expiring = null; // the part and its strip say why it cannot be read
    }
  }

  function openFirst(status) {
    const waits = status.parts.find((part) => DETAILS[part.name] && (isNotSet(part) || part.state === 'failed'))
      ?? status.parts.find((part) => part.name === 'management' && part.state === 'working');
    const fold = folds.get(first ?? waits?.name);
    first = null;
    if (fold) toggle(fold);
  }

  function paintLost(problem) {
    const key = `${problem.code} ${JSON.stringify(problem.values)}`;
    if (key !== lost) {
      fill(down, failure(problem, () => app.store.refresh()), h('div', { class: 'acts' }, log.folderButton()));
    }
    lost = key;
  }

  let isFirst = true;
  return {
    el: h('div', {}, down, well),
    async update(now) {
      state = now;
      down.hidden = !state.failure;
      well.hidden = !!state.failure;
      for (const fold of folds.values()) fold.update(state);
      if (state.failure) return paintLost(state.failure);
      lost = null;
      const { status } = state;
      setText(name, status.info.name);
      setText(about, aboutText(app, status));
      setText(since, dateTime(status.running_since));
      needed.hidden = !status.restart_needed;
      setup.update().then(() => { if (web) web.hidden = setup.isShown; });
      paintParts(status);
      if (isFirst) openFirst(status);
      isFirst = false;
      if (round++ % CERTIFICATE_EVERY === 0) {
        await readCertificate();
        if (!state.failure) paintParts(state.status);
      }
      return undefined;
    },
    /** After an exchange the dates are read at once. */
    renew() { round = 0; },
  };
}

function aboutText({ context }, { info }) {
  const text = t(`about.${info.role ?? info.kind}`, { version: info.version });
  // Two versions beside each other are a half finished update, so both are named.
  const other = context.version && context.version !== info.version;
  return other ? `${text}, ${t('about.tray', { version: context.version })}` : text;
}

/** A part without anything to set: the same strip, but nothing to open. */
function plainStrip(title) {
  const sub = h('span', { class: 'sub' });
  const end = h('span', { class: 'pocket' });
  const el = h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, title), sub), end);
  return {
    el,
    isOpen: false,
    setOpen() {},
    update() {},
    show({ reason, state }) {
      setText(sub, reason);
      sub.hidden = !reason;
      if (end.textContent !== state.text) fill(end, h('span', { class: `badge ${state.tone}` }, state.text));
    },
  };
}

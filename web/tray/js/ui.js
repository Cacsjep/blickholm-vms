// The pieces the pages of the tray window share, built from the kit's classes and tags.
import { confirmDialog, toast } from '../../js/kit.js';
import { call } from '../../js/api.js';
import { fill, h, setText } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';

/** For a call that waits until a person answered a window of the system. */
export const PERSON_LIMIT = 600_000;

export const badge = ({ text, tone }) => h('span', { class: `badge ${tone}` }, text);

/** `kind`: "", "primary" or "danger". */
export function pill(label, onclick, { kind = '', icon, disabled } = {}) {
  return h('button', { class: `pill ${kind}`, type: 'button', disabled, onclick }, icon && h('ak-icon', { name: icon }), label);
}

export const value = (text) => h('span', { class: 'val' }, text);

export const caption = (text) => h('div', { class: 'cap' }, text);

export const group = (...strips) => h('div', { class: 'group' }, strips);

/** The place at the end of a strip for more than one thing, or for a button. */
export const pocket = (...things) => h('span', { class: 'pocket' }, things);

/** A message that stays as long as it is true. `kind`: info, ok, warn or bad. */
export const banner = (kind, text, ...buttons) => h('ak-banner', { kind }, h('span', {}, text), buttons);

export const loading = () => h('ak-empty', { kind: 'loading', heading: t('page.reading') });

export function failure(problem, again) {
  const denied = problem.code === 'http.administrator_needed';
  const heading = t(denied ? 'page.not_allowed' : 'page.failed');
  return h('ak-empty', { kind: 'error', heading, text: errorText(problem) }, again && pill(t('action.again'), again));
}

/** Says why the buttons below it are off and offers the way out, or nothing for an administrator. */
export function rightsNote(app) {
  if (app.mayChange) return null;
  const elevate = pill(t('rights.elevate'), () => run(elevate, t('rights.elevating'), async () => {
    try {
      await call('POST', '/tray/elevate', undefined, { limit: PERSON_LIMIT }); // this window then closes
    } catch (problem) {
      sayFailure(problem);
    }
  }));
  return h('div', { class: 'notes' }, banner('info', t('rights.needed'), elevate));
}

/** The place below an action where it says that it runs and how it ended. */
export function outcome() {
  const el = h('div', { class: 'notes', 'aria-live': 'polite' });
  const show = (...kids) => fill(el, kids);
  return {
    el,
    ok: (text, ...buttons) => show(banner('ok', text, buttons)),
    warn: (text, ...buttons) => show(banner('warn', text, buttons)),
    bad: (problem) => show(banner('bad', errorText(problem))),
    doing: (text) => show(h('ak-spinner', { label: text })),
    clear: () => show(),
  };
}

/** Runs `work` while the button says what is being done and cannot be pressed again. */
export async function run(button, doing, work) {
  if (button.disabled) return;
  const kids = [...button.childNodes];
  const focused = document.activeElement === button;
  button.disabled = true;
  button.setAttribute('aria-busy', 'true');
  fill(button, h('ak-spinner', { label: doing }));
  try {
    await work();
  } finally {
    fill(button, kids);
    button.disabled = false;
    button.removeAttribute('aria-busy');
    if (focused && document.activeElement === document.body) button.focus();
  }
}

/** Asks before something is lost or interrupted. Resolves to true or false. */
export function ask({ title, text, ok }) {
  return confirmDialog(text, { title, ok, cancel: t('action.cancel'), danger: true });
}

export const say = (text, kind = 'ok') => toast(text, { kind });
export const sayFailure = (problem) => toast(errorText(problem), { kind: 'bad' });

/** Opens the web page of the product in the browser. */
export function webPageButton(kind) {
  const button = pill(t('web.open'), () => run(button, t('web.opening'), async () => {
    try {
      await call('POST', '/tray/open-page');
    } catch (problem) {
      if (problem.status === 404) say(t('web.later'), 'warn');
      else sayFailure(problem);
    }
  }), { kind });
  return button;
}

/**
 * A strip with a field, and below it the sentence that says what is wrong with its text.
 * `onenter` runs when Enter is pressed in it.
 */
export function fieldStrip({ label, value: text = '', type, placeholder, disabled, onenter }) {
  const field = h('ak-field', { label, value: text, type, placeholder, disabled, maxlength: 1000 });
  const note = h('p', { class: 'hint bad', role: 'alert', hidden: true });
  const setError = (sentence) => {
    field.error = sentence;
    setText(note, sentence);
    note.hidden = !sentence;
  };
  field.addEventListener('input', () => setError(''));
  field.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && e.target.matches('input')) onenter?.();
  });
  return { el: h('div', {}, h('div', { class: 'row' }, h('span', { class: 'grow' }, label), field), note), field, setError };
}

/** `print` as the service gives it: 64 hex digits, with or without colons. */
export function fingerprint(title, print) {
  const bytes = print.replaceAll(':', '').match(/../g) ?? [];
  const whole = bytes.join(':');
  const groups = [];
  for (let at = 0; at < bytes.length; at += 4) groups.push(h('span', {}, bytes.slice(at, at + 4).join(':')));
  return h('div', { class: 'row' },
    h('span', { class: 'grow' }, h('span', { class: 'title' }, title), h('span', { class: 'sub mono print' }, groups)),
    pocket(copyButton(whole, 'fingerprint.copy', 'fingerprint.copied')));
}

/** `label` and `done` are the keys of its name and of what it says afterwards. */
export function copyButton(text, label, done) {
  const name = t(label);
  return h('button', {
    class: 'pill icon',
    type: 'button',
    'aria-label': name,
    'data-tip': name,
    async onclick() {
      if (await copy(text)) say(t(done));
      else say(t('copy.failed'), 'warn');
    },
  }, h('ak-icon', { name: 'copy' }));
}

/** The clipboard of the browser needs a secure page, which the page of a tray window may not be. */
async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = h('textarea', { readonly: true });
    area.value = text;
    document.body.append(area);
    area.select();
    const copied = document.execCommand('copy');
    area.remove();
    return copied;
  }
}

/**
 * A place that shows what `load` brings: reading, the content of `paint(document)`, or the failure
 * with a way to try again. It is painted anew only when the answer is another one.
 */
export function panel(load, paint) {
  const el = h('div', {}, loading());
  let shown = null;
  let asking = false;
  const read = async () => {
    if (asking) return;
    asking = true;
    let key;
    let make;
    try {
      const doc = await load();
      key = JSON.stringify(doc);
      make = () => paint(doc);
    } catch (problem) {
      key = `failed ${problem.code} ${JSON.stringify(problem.values)}`;
      make = () => failure(problem, read);
    }
    asking = false;
    if (key === shown) return;
    api.failed = key.startsWith('failed ');
    shown = key;
    fill(el, make());
  };
  const api = { el, read, failed: false };
  read();
  return api;
}

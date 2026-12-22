// The pieces every surface shares, built from the kit's classes and tags.
import { confirmDialog, toast } from './kit.js';
import { fill, h, setText } from './dom.js';
import { icon as drawn, isOwn } from './icons.js';
import { errorText, t } from './lang.js';

/** An icon by its name, one of the product's own or one of the kit's. */
export const sign = (name, kind = '') => (isOwn(name) ? h('span', { class: `sign ${kind}` }, drawn(name)) : h('ak-icon', { class: `sign ${kind}`, name }));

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

/** Lets `el` come in, once. The class goes when it has: with it the browser would play the animation
 *  again each time `el` or something around it was hidden for a while. */
export function comeIn(el) {
  el.classList.add('in');
  el.addEventListener('animationend', (e) => { if (e.target === el) standStill(el); });
  return el;
}

/** Nothing in `el` comes in: it was there before and is only drawn again. */
export function standStill(el) {
  for (const one of [el, ...el.querySelectorAll('.in')]) one.classList.remove('in');
}

export const loading = () => h('ak-empty', { kind: 'loading', heading: t('page.reading') });

export function failure(problem, again) {
  const denied = problem.code === 'http.administrator_needed';
  const heading = t(denied ? 'page.not_allowed' : 'page.failed');
  return h('ak-empty', { kind: 'error', heading, text: errorText(problem) }, again && pill(t('action.again'), again));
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

/** The kit shows no more messages than this at the same time. */
const MOST_SAID = 4;
/** What takes the last messages away again. For one that is gone already it does nothing. */
let said = [];

/** A message that passes. It lies over the page and outlives the view it came from. */
export function say(text, kind = 'ok') {
  said = [...said, toast(text, { kind })].slice(-MOST_SAID);
}

export const sayFailure = (problem) => say(errorText(problem), 'bad');

/** Takes every message away: the next reader may be somebody else. */
export function unsay() {
  for (const leave of said) leave();
  said = [];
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

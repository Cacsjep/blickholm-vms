// The texts of the page in the language of the reader. A text has a key in lang/<language>.json;
// English is the fallback for a missing one.

export const LANGUAGES = ['en', 'de'];

const STORE = 'bh.lang';
const HOLE = /\{(\w+)\}/g;
const MOMENT = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z$/;
/** Values that are a word of the service and not a name, so they have texts of their own. */
const WORDS = ['which', 'kind', 'wanted', 'right', 'setting'];

let current = 'en';
let texts = {};
let english = {};

export const language = () => current;

/**
 * Loads the language of `?lang=`, else `given` (what a program around the page says), else the one
 * chosen before, else that of the browser.
 */
export async function startLanguage(given) {
  english = await load('en');
  await use(forced() ?? given ?? kept() ?? navigator.language.slice(0, 2).toLowerCase());
}

/** Changes the language and keeps the choice. A forced one (the gallery) is not kept. */
export async function chooseLanguage(name) {
  if (!forced()) {
    try { localStorage.setItem(STORE, name); } catch { /* storage is off */ }
  }
  await use(name);
}

async function use(name) {
  current = LANGUAGES.includes(name) ? name : 'en';
  try {
    texts = current === 'en' ? english : await load(current);
  } catch (problem) {
    console.warn(`The language ${current} could not be loaded.`, problem);
    current = 'en';
    texts = english;
  }
  document.documentElement.lang = current;
}

async function load(name) {
  const response = await fetch(new URL(`../lang/${name}.json`, import.meta.url));
  if (!response.ok) throw new Error(`status ${response.status}`);
  return response.json();
}

const forced = () => new URLSearchParams(location.search).get('lang');

function kept() {
  try { return localStorage.getItem(STORE); } catch { return null; }
}

/**
 * How numbers, dates and times are written: the chosen language in the region of the system, or
 * that of `?region=` (the gallery). English in Austria has 24 hours, in the United States 12.
 */
function locale() {
  const given = new URLSearchParams(location.search).get('region');
  const system = /-([A-Z]{2}|\d{3})(?=-|$)/.exec(navigator.language)?.[1];
  const region = /^[A-Z]{2}$/i.test(given) ? given.toUpperCase() : system;
  return region ? `${current}-${region}` : current;
}

const lookup = (key) => texts[key] ?? english[key];

/** The text of a key. Numbers in `values` are written for the region; give a port as a string. */
export function t(key, values = {}) {
  const text = lookup(key);
  if (text === undefined) return key;
  return text.replace(HOLE, (hole, name) => (name in values ? shown(values[name]) : hole));
}

/** The text of `<key>.one` or `<key>.other`, with the number as `{n}`. */
export function count(key, n) {
  return t(`${key}.${n === 1 ? 'one' : 'other'}`, { n });
}

/** The sentence for an error `{ code, values, error }`, in English when the language has none. */
export function errorText(error) {
  return coded('error', error) ?? (error.error || error.message || t('error.page.unknown'));
}

/** The sentence for what a part of the service is doing: `{ code, values, sentence }`. */
export function activityText(what) {
  return coded('activity', what) ?? what.sentence;
}

/** The name of a health part. One the page does not know is shown as the service calls it. */
export const partName = (name) => lookup(`part.${name}`) ?? name;

/** Null when there is no text, or when it needs a value that the service did not give. */
function coded(prefix, { code, values = {} }) {
  const text = lookup(`${prefix}.${code}`);
  if (text === undefined) return null;
  const known = translated(values);
  let complete = true;
  const sentence = text.replace(HOLE, (hole, name) => {
    if (known[name] === undefined) complete = false;
    return shown(known[name]);
  });
  return complete ? sentence : null;
}

function translated(values) {
  const known = { ...values };
  for (const name of WORDS) {
    const word = values[name] && lookup(`value.${name}.${values[name].replaceAll(' ', '_')}`);
    if (word) known[name] = word;
  }
  for (const name of ['cause', 'reason']) if (values[name]) known[name] = because(name, values);
  if (values.cause && !values.reason) known.reason = because('reason', values);
  return known;
}

/**
 * The cause inside an error, in the language of the reader when its code is known: `cause_code` or
 * `reason_code`, or for a reason also `cause`. Else what the system said, as a quotation.
 */
function because(name, values) {
  const code = values[`${name}_code`] ?? values.cause;
  const inner = { ...values, cause: undefined, reason: name === 'reason' ? undefined : values.reason };
  const own = code && (coded('error', { code, values: inner }) ?? coded('cause', { code, values: inner }));
  if (own) return own;
  return values[name] && t('page.quote', { text: values[name] });
}

function shown(value) {
  if (typeof value === 'number') return number(value);
  const text = String(value);
  return MOMENT.test(text) ? dateTime(text) : text;
}

let collator = null;

/** Orders two names as the language does, with 2 before 10. */
export function compare(a, b) {
  if (collator?.of !== current) collator = { of: current, order: new Intl.Collator(current, { numeric: true }) };
  return collator.order.compare(a, b);
}

export const number = (value) => new Intl.NumberFormat(locale()).format(value);

const moment = (given) => new Date(typeof given === 'number' ? given * 1000 : given);

/** The formatters that were made: the timeline writes many times for each picture it draws. */
const formatters = new Map();

function written(given, options) {
  const key = `${locale()} ${JSON.stringify(options)}`;
  if (!formatters.has(key)) formatters.set(key, new Intl.DateTimeFormat(locale(), options));
  return formatters.get(key).format(moment(given));
}

/** `given` is seconds since 1970, or a UTC text such as `2026-12-22T14:03:07Z`. */
export const date = (given) => written(given, { dateStyle: 'medium' });

export const dateTime = (given) => written(given, { dateStyle: 'medium', timeStyle: 'medium' });

/** The time of the day, with seconds unless it is `short`. */
export const time = (given, { short = false } = {}) => written(given, { timeStyle: short ? 'short' : 'medium' });

/** The day without its year, for a scale. */
export const day = (given) => written(given, { weekday: 'short', day: 'numeric', month: 'short' });

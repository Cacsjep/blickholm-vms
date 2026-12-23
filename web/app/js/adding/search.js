// Looking for cameras in the network of the recording server, beside the field of the address. What a camera says
// about itself is shown as text and believed in nothing: it only fills the form.
import { fill, h } from '../../../js/dom.js';
import { compare, errorText, t } from '../../../js/lang.js';
import { badge, banner, pill, pocket, run } from '../../../js/ui.js';
import { offers, readOf } from '../act.js';

const NAME = 'device.search';
const SECONDS = 5;
/** The service sends no more than this either. */
const MOST = 500;
/** A longer list has a field to filter it. */
const FILTER_FROM = 10;

/** One for each wizard, so a search that runs, and what it found, outlive the step. */
export class Search {
  answer = null;
  problem = null;
  running = null;

  constructor(server) {
    this.server = server;
    /** Without an answer the button stays away: the address can be typed all the same. */
    this.isOffered = offers(NAME).catch(() => false);
  }

  /** Whoever starts it while it runs waits for the same search. */
  start() {
    this.running ??= this.#ask().finally(() => { this.running = null; });
    return this.running;
  }

  async #ask() {
    this.answer = null;
    this.problem = null;
    try {
      this.answer = await readOf(NAME, this.server.id, { seconds: SECONDS });
    } catch (problem) {
      this.problem = problem;
    }
  }
}

const titleOf = ({ name, model, address }) => name || model || address;

/** What the title does not say. A camera may answer in two ways, so the way that is not the usual one is named. */
function detailOf(one) {
  const title = titleOf(one);
  const place = one.port ? `${one.address}:${one.port}` : one.address;
  return [one.model !== title && one.model, place !== title && place, one.driver !== 'onvif' && one.driver.toUpperCase()].filter(Boolean).join(', ');
}

/** `choose(found)` puts one into the form. `mark()` shows which of them stands in the form. `entered.searches`: a scene
 *  begins with the search. */
export function searchPart(search, entered, choose) {
  let rows = [];
  const notes = h('div', { class: 'notes', 'aria-live': 'polite' });
  const list = h('div');
  const button = pill(t('action.device.search.label'), go, { icon: 'search' });
  const el = h('div', { hidden: true }, h('div', { class: 'acts' }, button), notes, list);

  async function go() {
    fill(notes);
    fill(list);
    await run(button, t('adding.search.doing'), () => search.start());
    paint();
  }

  function paint() {
    const { answer, problem, server } = search;
    const found = answer?.found ?? [];
    const problems = problem ? [problem] : answer?.errors ?? [];
    const kind = found.length ? 'warn' : 'bad';
    fill(notes, [...new Set(problems.map(errorText))].map((text) => banner(kind, text)),
      answer && !found.length && !problems.length && banner('info', t('adding.search.none', { server: server.name })));
    fill(list, found.length > 0 && results(found));
    mark();
  }

  function results(found) {
    const sorted = found.slice(0, MOST).sort((a, b) => !!a.known - !!b.known || compare(titleOf(a), titleOf(b)) || compare(a.address, b.address));
    rows = sorted.map((one) => ({ one, el: row(one), text: [one.name, one.model, one.address, one.serial, one.mac, ...(one.about ?? [])].filter(Boolean).join('\n').toLowerCase() }));
    const none = h('p', { class: 'hint', hidden: true }, t('adding.search.no_match'));
    const box = h('div', { class: 'picker', role: 'group', 'aria-label': t('adding.search.found') }, rows.map((each) => each.el), none);
    if (rows.length <= FILTER_FROM) return box;
    const filter = h('ak-field', { type: 'search', label: t('adding.search.filter'), placeholder: t('adding.search.filter') });
    filter.addEventListener('input', () => {
      const term = filter.value.trim().toLowerCase();
      for (const each of rows) each.el.hidden = !each.text.includes(term);
      none.hidden = rows.some((each) => !each.el.hidden);
    });
    // In the fields of the form Enter goes to the next step.
    filter.addEventListener('keydown', (e) => { if (e.key === 'Enter') e.stopPropagation(); });
    return [h('div', { class: 'bar' }, filter), box];
  }

  function row(one) {
    const detail = detailOf(one);
    const text = h('span', { class: 'grow' }, h('span', { class: 'title' }, titleOf(one)), detail && h('span', { class: 'sub' }, detail));
    if (one.known) return h('div', { class: 'row two' }, text, pocket(badge({ text: t('adding.search.known'), tone: '' })));
    return h('button', { class: 'row two', type: 'button', onclick: () => { choose(one); mark(); } }, text);
  }

  function mark() {
    const isIn = (one) => one.driver === entered.driver && one.address === entered.address.trim() && (one.port ?? 0) === entered.port;
    for (const { one, el: strip } of rows) if (!one.known) strip.setAttribute('aria-pressed', String(isIn(one)));
  }

  search.isOffered.then((is) => {
    el.hidden = !is;
    if (!is) return;
    if (!search.running && !entered.searches) return paint();
    entered.searches = false;
    go();
  });
  return { el, mark };
}

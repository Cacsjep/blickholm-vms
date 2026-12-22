// The recording servers or the failover servers: finding, comparing, accepting, one or many.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { copyButton, failure, pill, run } from '../parts.js';
import { addressForOthers, ofRole, select, SORTS, STATES, waiting } from '../servers.js';
import { rowList, serverRow } from './server-row.js';

/** So many strips are drawn at first, and with every press on "Show more". */
const STEP = 100;

export function serversView(app, role) {
  const { decisions, store } = app;
  const wanted = { term: '', state: '', sort: 'need' };
  const picked = new Set();
  let most = STEP;
  let matching = [];
  let instead = null;

  const search = h('ak-field', { type: 'search', placeholder: t('servers.search') });
  const states = pick(t('servers.filter'), wanted.state, [['', t('servers.every_state')], ...STATES.map((state) => [state, t(`server.state.${state}`)])], (value) => change({ state: value }));
  const sorts = pick(t('servers.sort'), wanted.sort, SORTS.map((sort) => [sort, t(`servers.sort.${sort}`)]), (value) => change({ sort: value }));
  search.addEventListener('input', () => change({ term: search.value }));
  const all = h('ak-check', { onchange: (e) => pickAll(e.detail) }, t('servers.pick_all'));
  const shown = h('div', { class: 'cap' });
  const list = h('div', { class: 'group', role: 'list', 'aria-label': t(`servers.${role}`) });
  const draw = rowList(list, (id) => serverRow(app, id, { onpick: (on) => pickOne(id, on) }));
  const none = h('ak-empty', { icon: 'search', heading: t('servers.none_found'), text: t('servers.none_found.why') }, pill(t('servers.show_all'), reset));
  const more = pill('', () => {
    most += STEP;
    paint();
  });
  const accept = pill('', () => run(accept, t('servers.accepting'), async () => {
    await decisions.runAll(waiting(chosen()), 'accept');
    picked.clear();
  }).then(paint), { kind: 'primary' });
  const actions = h('div', {}, accept);
  const other = h('div');
  const well = h('div', {},
    h('p', { class: 'about' }, t('servers.compare')),
    h('div', { class: 'bar' }, search, states, sorts),
    h('div', { class: 'caprow' }, shown, all), list, none, h('div', { class: 'acts' }, more));

  const chosen = () => matching.filter((server) => picked.has(server.id));

  /** Another search, filter or order: what was decided before no longer holds its place. */
  function change(part) {
    Object.assign(wanted, part);
    most = STEP;
    decisions.settle();
    find();
    const ids = new Set(matching.map((server) => server.id));
    for (const id of picked) if (!ids.has(id)) picked.delete(id);
    paint();
  }

  function reset() {
    search.value = '';
    states.value = '';
    change({ term: '', state: '' });
  }

  function pickOne(id, on) {
    if (on) picked.add(id);
    else picked.delete(id);
    paint();
  }

  function pickAll(on) {
    picked.clear();
    if (on) for (const server of matching) picked.add(server.id);
    paint();
  }

  function find() {
    matching = select(ofRole(store.state.system.servers, role), wanted, (id) => decisions.of(id)?.from);
  }

  function paint() {
    draw(matching.slice(0, most), (server) => ({ picked: picked.has(server.id) }));
    const total = ofRole(store.state.system.servers, role).length;
    const n = chosen().length;
    setText(shown, n ? t('servers.picked', { n, all: matching.length }) : t('servers.shown', { n: matching.length, all: total }));
    all.checked = matching.length > 0 && n === matching.length;
    none.hidden = matching.length > 0;
    more.parentElement.hidden = matching.length <= most;
    setText(more, t('servers.more', { n: Math.min(STEP, matching.length - most) }));
    const ready = waiting(chosen()).length;
    if (accept.getAttribute('aria-busy') === 'true') return;
    setText(accept, t('servers.accept_picked', { n: ready }));
    actions.hidden = !ready;
  }

  /** The place of the list when there is nothing to list, or null. */
  function nothing({ system }) {
    if (system.servers_error) return { key: JSON.stringify(system.servers_error), make: () => failure(system.servers_error, () => store.refresh()) };
    if (ofRole(system.servers, role).length) return null;
    return { key: 'empty', make: () => empty(role, addressForOthers({ system })) };
  }

  return {
    el: h('div', {}, other, well),
    actions,
    update(state) {
      const now = nothing(state);
      if (now?.key !== instead) fill(other, now?.make());
      instead = now?.key;
      well.hidden = !!now;
      actions.hidden = !!now;
      if (now) return;
      find();
      paint();
    },
    stop: () => decisions.settle(),
  };
}

function pick(label, value, options, onchoose) {
  const el = h('ak-select', { label, value }, options.map(([name, text]) => h('option', { value: name }, text)));
  el.addEventListener('change', (e) => onchoose(e.detail));
  return el;
}

function empty(role, address) {
  return h('ak-empty', { icon: role === 'failover' ? 'refresh' : 'camera', heading: t(`servers.empty.${role}`), text: t(`servers.empty.${role}.do`, { address }) },
    h('span', { class: 'val' }, address), copyButton(address, 'servers.copy_address', 'servers.copied_address'));
}

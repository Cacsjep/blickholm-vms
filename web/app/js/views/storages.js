// The storages of a recording server: where it keeps the recordings, for how long and how much of the disk.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { caption, failure, loading } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { follow } from '../follow.js';
import { editor } from '../form.js';
import { rowList } from './server-row.js';
import { fact } from './strips.js';

const EVERY = 15_000;
const MOST_GB = 1_000_000;
const PLACES = { 'name.invalid': 'name', 'storage.name_taken': 'name', 'storage.default_needed': 'is_default' };

const label = (key) => t(`action.storage.set.${key}.label`);

const FIELDS = () => [
  { key: 'name', kind: 'text', label: label('name'), needed: true },
  { key: 'days', kind: 'amount', label: label('days'), unit: t('unit.days'), least: 1, most: 3650, needed: true },
  { key: 'limit_gb', kind: 'amount', label: label('limit_gb'), placeholder: t('storage.no_limit'), unit: 'GB', least: 1, most: MOST_GB },
  { key: 'reserve_gb', kind: 'amount', label: label('reserve_gb'), unit: 'GB', least: 1, most: MOST_GB, needed: true },
  { key: 'is_default', kind: 'switch', label: label('is_default') },
];

function one(app, first, changed) {
  let storage = first;
  const form = editor(FIELDS(), {
    places: PLACES,
    async save(changes) {
      const problem = await app.acts.save('storage.set', storage, changes);
      if (problem === undefined) await changed();
      return problem;
    },
  });
  return {
    el: h('div', { class: 'apart' }, h('div', { class: 'group' }, fact(t('storage.path'), storage.path)), h('div', { class: 'apart' }, form.el)),
    update(now) {
      storage = now;
      form.update({ name: now.name, days: now.keep.days, limit_gb: now.keep.limit_gb ?? 0, reserve_gb: now.reserve_gb, is_default: now.is_default });
    },
  };
}

export function serverStorages(app, server) {
  let isShown = false;
  let storages = [];
  const other = h('div', {}, loading());
  const list = h('div');
  const draw = rowList(list, (id) => one(app, storages.find((storage) => storage.id === id), () => reading.again()));
  const reading = follow(() => readOf('storage.list', server), {
    every: EVERY,
    show(now) {
      isShown = true;
      storages = now;
      fill(other, !now.length && h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, t('storage.none')))));
      draw(now);
    },
    fail: (problem) => { if (!isShown) fill(other, failure(problem, () => reading.again())); },
  });
  return { el: h('div', { class: 'part' }, caption(t('storage.title')), other, list), stop: reading.stop };
}

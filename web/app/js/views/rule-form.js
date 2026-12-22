// The form of a rule, new or stored, in a dialog.
import { h } from '../../../js/dom.js';
import { compare, t } from '../../../js/lang.js';
import { loading, pill, run } from '../../../js/ui.js';
import { make, readOf } from '../act.js';
import { editor } from '../form.js';
import { hasDevices } from '../servers.js';
import { each } from '../things.js';
import { cameraPicker } from './camera-picker.js';

const label = (key) => t(`action.rule.set.${key}.label`);

/** What a new rule begins with: the defaults of the service. */
const NEW = { name: '', while: 'motion', is_on: true, any_camera: 'any', cameras: [], but_not: [], stream: 'large', before: 10, after: 10, before_from: 'same_stream', days: 0, storage: '', sound: false, metadata: true };

const PLACES = { 'name.invalid': 'name', 'rule.cameras_unclear': 'cameras', 'rule.camera_unknown': 'cameras' };

const valuesOf = ({ name, while: lasts, is_on: isOn, cameras, but_not: butNot, record }) => ({
  ...record, name, while: lasts, is_on: isOn, but_not: butNot, any_camera: cameras.which, cameras: cameras.sensors ?? [], days: record.days ?? 0, storage: record.storage ?? '',
});

/** A rule names a storage by its name, because it is for many servers. A server that does not answer is left out. */
async function storageNames(servers) {
  const names = new Set();
  await each(servers, async ({ id }) => {
    const storages = await readOf('storage.list', id).catch(() => []);
    for (const { name } of storages) names.add(name);
  });
  return [...names].sort(compare);
}

function fields(app, storages) {
  const onMotion = (all) => all.while === 'motion';
  const picker = (wanted) => (changed) => cameraPicker(app, label(wanted), changed);
  return [
    { key: 'name', kind: 'text', label: label('name'), needed: true },
    { key: 'while', kind: 'seg', label: label('while'), options: ['motion', 'always'].map((one) => [one, t(`rule.while.${one}`)]) },
    { key: 'is_on', kind: 'switch', label: label('is_on') },
    { key: 'any_camera', kind: 'seg', label: label('cameras'), options: [['any', t('rule.cameras.any')], ['these', t('rule.cameras.these')]] },
    { key: 'cameras', wide: true, make: picker('cameras'), needed: true, only: (all) => all.any_camera === 'these' },
    { key: 'but_not', wide: true, make: picker('but_not'), only: (all) => all.any_camera === 'any' },
    { key: 'stream', kind: 'select', label: label('stream'), options: ['large', 'small'].map((one) => [one, t(`rule.stream.${one}`)]) },
    { key: 'before', kind: 'amount', label: label('before'), placeholder: '0', unit: 's', least: 0, most: 30, only: onMotion },
    { key: 'after', kind: 'amount', label: label('after'), placeholder: '0', unit: 's', least: 0, most: 3600, only: onMotion },
    { key: 'before_from', kind: 'select', label: label('before_from'), options: ['same_stream', 'small'].map((one) => [one, t(`rule.before_from.${one}`)]), only: (all) => onMotion(all) && all.before > 0 && all.stream === 'large' },
    { key: 'days', kind: 'amount', label: label('days'), placeholder: t('rule.days.storage'), unit: t('unit.days'), least: 1, most: 3650 },
    { key: 'storage', kind: 'select', label: label('storage'), options: [['', t('rule.storage.camera')], ...storages.map((name) => [name, name])] },
    { key: 'sound', kind: 'switch', label: label('sound') },
    { key: 'metadata', kind: 'switch', label: label('metadata') },
  ];
}

/** What the service takes: either any camera or a list, never both. */
function inputsOf(changes, all) {
  const { any_camera: which, cameras, but_not: butNot, ...others } = changes;
  if (which === undefined && cameras === undefined && butNot === undefined) return others;
  if (all.any_camera === 'any') return { ...others, any_camera: true, but_not: all.but_not };
  // In a list there is nobody to leave out.
  return { ...others, cameras: all.cameras, but_not: [] };
}

/** `rule`: the one to change, or null for a new one. `saved()` runs when it is stored. */
export async function ruleForm(app, rule, saved) {
  const { acts, store } = app;
  const body = h('div', {}, loading());
  const ok = pill(t(rule ? 'action.save' : 'action.rule.add.label'), () => run(ok, t('form.saving'), async () => {
    dialog.setAttribute('fixed', '');
    const isDone = await form.send();
    dialog.removeAttribute('fixed');
    if (isDone) dialog.close('ok');
  }), { kind: 'primary', disabled: true });
  ok.slot = 'foot';
  const dialog = h('ak-dialog', { class: 'roomy', label: rule ? t('rule.change', { name: rule.name }) : t('action.rule.add.label') }, body,
    h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': true }, t('action.cancel')), ok);
  let form = null;
  dialog.addEventListener('close', (e) => {
    // The lists and dates in the form send this event too.
    if (e.target !== dialog) return;
    setTimeout(() => dialog.remove(), 400); // after it has faded
  });
  document.body.append(dialog);
  dialog.open();

  const storages = await storageNames(store.state.system.servers.filter(hasDevices));
  if (!dialog.isConnected) return;
  form = editor(fields(app, storages), {
    isNew: !rule,
    hasBar: false,
    places: PLACES,
    async save(changes, all) {
      const given = inputsOf(changes, all);
      let problem;
      if (rule) problem = await acts.save('rule.set', rule, given);
      else problem = await make('rule.add', given).then(() => undefined, (why) => why);
      if (problem === undefined) await saved();
      return problem;
    },
  });
  form.update(rule ? valuesOf(rule) : NEW);
  body.replaceChildren(form.el);
  ok.disabled = false;
}

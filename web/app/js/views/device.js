// A device: how it is, how it is reached, what it is, and its cameras.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { caption, pill } from '../../../js/ui.js';
import { addressing, again as tryAgain, PLACES } from '../devices.js';
import { follow } from '../follow.js';
import { editor } from '../form.js';
import { keyOf } from '../nodes/registry.js';
import { noticeTexts, unprotected } from '../states.js';
import { rowList } from './server-row.js';
import { fact, linkRow, stateStrip, warnings } from './strips.js';

const EVERY = 2500;
/** The connection is not the one the system remembers, and only a person can say that this is right. */
const UNTRUSTED = ['driver.tls.changed', 'driver.tls.lost'];
const SEEN = ['maker', 'model', 'firmware', 'serial', 'mac'];

export function deviceView(app, { id }) {
  const { acts, store } = app;
  const { things } = store;
  let device = things.device(id);
  let seen = '';
  const trust = pill('', () => acts.press('device.trust', device));
  let isTrusting = null;
  const state = stateStrip(t('view.parts'), () => tryAgain(acts, device), trust);
  const open = warnings();
  const facts = h('div', { class: 'group' });
  const cameras = h('div', { class: 'group' });
  const draw = rowList(cameras, (sensor) => linkRow('sensor', 'cctv', sensor));
  const camerasCaption = caption(t('device.cameras'));

  const save = async (changes, all) => {
    // The service keeps a password only for the address it was entered for.
    if (changes.address !== undefined && all.login && !changes.password) return { code: 'device.password_needed', values: {} };
    return acts.save('device.set', device, changes);
  };
  const form = editor([
    { key: 'is_on', kind: 'switch', label: t('action.device.set.is_on.label') },
    ...addressing(device.driver),
  ], { save, places: PLACES, kind: 'primary' });

  const remove = pill(`${t('action.device.remove.label')}…`, async () => {
    const key = location.hash;
    if (await acts.press('device.remove', device) && location.hash === key) app.go(keyOf({ kind: 'server', id: device.server }));
  });

  function paintTrust() {
    trust.hidden = !UNTRUSTED.includes(device.state.error?.code) || !app.user.rights.includes('configure');
    trust.disabled = acts.isBusy(id);
    const isNow = trust.disabled && acts.of(id).action === 'device.trust';
    if (isNow === isTrusting) return;
    isTrusting = isNow;
    fill(trust, isNow ? h('ak-spinner', { label: t('device.trust.doing') }) : `${t('action.device.trust.label')}…`);
  }

  things.watch('device', [{ kind: 'device', id }]);
  things.more({ kind: 'device', id });
  // The state is followed more often than the tree needs it. When it cannot be read, the last one stays.
  const following = follow(() => things.follow(id), { every: EVERY, show: () => {}, fail: () => {} });

  return {
    el: h('div', {}, state.el, open.el, caption(t('device.data')), form.el, h('div', { class: 'apart' }, facts), camerasCaption, cameras),
    actions: h('div', {}, remove),
    update() {
      device = things.device(id);
      paintTrust();
      state.update(device.state);
      open.update([...noticeTexts(device.notices), ...(device.is_on ? unprotected(device) : [])]);
      form.update({ ...device, port: device.port ?? 0, login: device.login ?? '', password: '', path: device.settings?.path ?? '' });
      const next = JSON.stringify(device.seen);
      if (next !== seen) fill(facts, SEEN.filter((key) => device.seen?.[key]).map((key) => fact(t(`device.seen.${key}`), device.seen[key])));
      seen = next;
      const list = things.sensorsOf(id);
      draw(list);
      camerasCaption.hidden = !list.length;
      remove.disabled = acts.isBusy(id);
    },
    stop() {
      following.stop();
      things.watch('device', []);
      acts.settle();
    },
  };
}

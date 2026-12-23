// A device: how it is and what it is, its cameras, and how it is reached.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, number, t } from '../../../js/lang.js';
import { group, pill } from '../../../js/ui.js';
import { where } from '../address.js';
import { addressing, PLACES } from '../devices.js';
import { follow } from '../follow.js';
import { editor } from '../form.js';
import { keyOf } from '../nodes/registry.js';
import { noticeTexts, unprotected } from '../states.js';
import { beside, detailTabs, headStrip, section } from './detail.js';
import { rowList } from './server-row.js';
import { fact, headState, linkRow, retryButton, stateCause, warnings } from './strips.js';

const EVERY = 2500;
/** The connection is not the one the system remembers, and only a person can say that this is right. */
const UNTRUSTED = ['driver.tls.changed', 'driver.tls.lost'];
const SEEN = ['maker', 'model', 'firmware', 'serial', 'mac'];
/** So many of the fields are not about how it is reached: whether it is in use, and its name. */
const GENERAL = 2;

const seenLabel = (key) => t(`device.seen.${key}`);

export function deviceView(app, { id }) {
  const { acts, store } = app;
  const { things } = store;
  let device = things.device(id);
  let seen = null;
  const trust = pill('', () => acts.press('device.trust', device));
  let isTrusting = null;
  const remove = pill(`${t('action.device.remove.label')}…`, async () => {
    const { key } = where();
    if (await acts.press('device.remove', device) && where().key === key) app.go(keyOf({ kind: 'server', id: device.server }));
  });
  const head = headStrip(remove);
  const cause = stateCause(retryButton(acts, () => device), trust);
  const open = warnings();
  const facts = h('div', { class: 'group' });
  const about = section(t('device.data'), null, facts);
  const cameras = h('div', { class: 'group' });
  const draw = rowList(cameras, (sensor) => linkRow('sensor', 'cctv', sensor));
  const noCameras = h('span', { class: 'grow' });
  const none = group(h('div', { class: 'row says' }, noCameras));

  const save = async (changes, all) => {
    // The service keeps a password only for the address it was entered for.
    if (changes.address !== undefined && all.login && !changes.password) return { code: 'device.password_needed', values: {} };
    return acts.save('device.set', device, changes);
  };
  const form = editor([
    { key: 'is_on', kind: 'switch', label: t('action.device.set.is_on.label') },
    ...addressing(device.driver),
  ], {
    save, places: PLACES, kind: 'primary',
    arrange: (strips) => beside(section(t('device.general'), null, group(strips.slice(0, GENERAL))), section(t('detail.connection'), null, group(strips.slice(GENERAL)))),
  });
  const tabs = detailTabs([
    { name: 'overview', label: t('detail.overview'), el: beside(section(t('device.cameras'), null, cameras, none), about) },
    { name: 'connection', label: t('detail.connection'), el: form.el },
  ]);

  function paintTrust() {
    trust.hidden = !UNTRUSTED.includes(device.state.error?.code) || !app.user.rights.includes('configure');
    trust.disabled = acts.isBusy(id);
    const isNow = trust.disabled && acts.of(id).action === 'device.trust';
    if (isNow === isTrusting) return;
    isTrusting = isNow;
    fill(trust, isNow ? h('ak-spinner', { label: t('device.trust.doing') }) : `${t('action.device.trust.label')}…`);
  }

  function paintCameras(list, { isWhole, problem }) {
    draw(list);
    none.hidden = list.length > 0;
    setText(noCameras, problem ? errorText(problem) : t(isWhole ? 'device.cameras.none' : 'page.reading'));
  }

  things.watch('device', [{ kind: 'device', id }]);
  things.more({ kind: 'device', id });
  // The state is followed more often than the tree needs it. When it cannot be read, the last one stays.
  const following = follow(() => things.follow(id), { every: EVERY, show: () => {}, fail: () => {} });

  return {
    hasHead: true,
    el: h('div', {}, head.el, cause.el, open.el, tabs.el),
    update() {
      device = things.device(id);
      const list = things.sensorsOf(id);
      const below = things.below({ kind: 'device', id });
      head.update({
        icon: 'device', name: device.name, kind: t('device.kind'), ...headState(device.state),
        facts: [
          [t('action.device.set.address.label'), device.address], ...['maker', 'model', 'firmware'].map((key) => [seenLabel(key), device.seen?.[key]]),
          [t('device.cameras'), below.isWhole && number(list.length)],
        ],
      });
      remove.disabled = acts.isBusy(id);
      paintTrust();
      cause.update(device.state);
      open.update([...noticeTexts(device.notices), ...(device.is_on ? unprotected(device) : [])]);
      form.update({ ...device, port: device.port ?? 0, login: device.login ?? '', password: '', path: device.settings?.path ?? '' });
      const known = SEEN.filter((key) => device.seen?.[key]);
      const next = JSON.stringify(known.map((key) => device.seen[key]));
      if (next !== seen) fill(facts, known.map((key) => fact(seenLabel(key), device.seen[key])));
      seen = next;
      about.hidden = !known.length;
      paintCameras(list, below);
    },
    stop() {
      tabs.stop();
      following.stop();
      things.watch('device', []);
      acts.settle();
    },
  };
}

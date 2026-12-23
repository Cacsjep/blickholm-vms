// The hardware a camera belongs to: how it is reached and what it is. It is changed in its own page.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { group } from '../../../js/ui.js';
import { unprotected } from '../states.js';
import { section } from './detail.js';
import { fact, linkRow, warnings } from './strips.js';

const SEEN = ['maker', 'model', 'firmware'];

export function cameraDevice() {
  const notes = warnings();
  const place = group();
  const facts = group();
  let link = null;
  let drawn = '';
  return {
    el: h('div', { class: 'area-column' }, notes.el, section(t('device.kind'), null, place), section(t('detail.connection'), null, facts)),
    /** Gives whether something there wants to be looked at. */
    update({ device, device_state: state }) {
      const open = unprotected(device);
      notes.update(open);
      if (!link) {
        link = linkRow('device', 'device', device.id);
        fill(place, link.el);
      }
      link.update({ name: device.name, state });
      const all = [[t('action.device.set.address.label'), device.address], [t('action.device.add.driver.label'), t(`driver.${device.driver}`)],
        ...SEEN.map((key) => [t(`device.seen.${key}`), device.seen?.[key]])].filter(([, text]) => text);
      const next = JSON.stringify(all);
      if (next !== drawn) fill(facts, all.map((one) => fact(...one)));
      drawn = next;
      return open.length > 0;
    },
  };
}

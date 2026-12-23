// The management server: what it is, since when it runs, and how its parts are.
import { h } from '../../../js/dom.js';
import { overall } from '../../../js/health.js';
import { dateTime, t } from '../../../js/lang.js';
import { headStrip, section } from './detail.js';
import { partsList } from './parts-list.js';

/** What is not set in the tray app says itself what helps. */
const isSetThere = (part) => ['listener', 'certificate'].includes(part.name);

export function managementView() {
  const head = headStrip();
  const parts = partsList();
  const where = h('p', { class: 'hint' }, t('management.where'));
  return {
    hasHead: true,
    el: h('div', {}, head.el, h('div', { class: 'abreast' }, section(t('view.parts'), null, parts.el, where))),
    update({ system }) {
      const { info, running_since: since, parts: now } = system.management;
      head.update({
        icon: 'management', name: info.name, kind: t('part.management'), state: overall({ state: { status: { parts: now } } }),
        facts: [[t('fact.version'), info.version], [t('fact.since'), dateTime(since)]],
      });
      parts.update(now);
      where.hidden = !now.some((part) => part.state === 'failed' && isSetThere(part));
    },
  };
}

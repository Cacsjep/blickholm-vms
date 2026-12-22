// The management server: what it is, since when it runs, and how its parts are.
import { h, setText } from '../../../js/dom.js';
import { dateTime, t } from '../../../js/lang.js';
import { caption, group, value } from '../../../js/ui.js';
import { partsList } from './parts-list.js';

export function managementView() {
  const facts = ['name', 'version', 'since'].map((key) => ({ key, el: value('') }));
  const parts = partsList();
  /** What is not set in the tray app says itself what helps. */
  const isSetThere = (part) => ['listener', 'certificate'].includes(part.name);
  const where = h('p', { class: 'hint' }, t('management.where'));
  return {
    el: h('div', {},
      caption(t('part.management')),
      group(facts.map(({ key, el }) => h('div', { class: 'row' }, h('span', { class: 'grow' }, t(`fact.${key}`)), el))),
      caption(t('view.parts')), parts.el, where),
    update({ system }) {
      const { info, running_since: since, parts: now } = system.management;
      const texts = { name: info.name, version: info.version, since: dateTime(since) };
      for (const { key, el } of facts) setText(el, texts[key]);
      parts.update(now);
      where.hidden = !now.some((part) => part.state === 'failed' && isSetThere(part));
    },
  };
}

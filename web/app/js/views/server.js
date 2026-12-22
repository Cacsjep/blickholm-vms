// One recording server or failover server: what it registered with, its state and the decisions.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { decide } from '../decide.js';
import { badge, banner, caption, fingerprint, group, pill, value } from '../parts.js';
import { findServer, stateBadge } from '../servers.js';
import { decisionText } from './server-row.js';

const FACTS = ['name', 'role', 'address', 'version'];
const GROUPS = { active: 'recording/local', failover: 'failover/local' };

export function serverView(app, { id }) {
  let server = null;
  let drawn = null;
  const { decisions } = app;
  const facts = FACTS.map((key) => ({ key, el: value('') }));
  const state = h('span', { class: 'pocket' });
  const meaning = h('span', { class: 'sub' });
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const print = h('div', { class: 'group' });
  const accept = pill(t('server.accept'), () => decide(app, server, 'accept'), { kind: 'primary' });
  const refuse = pill(`${t('server.refuse')}…`, () => decide(app, server, 'refuse'));
  const remove = pill(`${t('server.remove')}…`, async () => {
    const { role } = server;
    const key = location.hash;
    // Whoever went elsewhere in the meantime stays there.
    if (await decide(app, server, 'remove') && location.hash === key) app.go(GROUPS[role]);
  });

  function paint(entry) {
    const busy = decisions.isBusy(id);
    fill(state, busy ? h('ak-spinner', { label: t(`server.${entry.action}.doing`) }) : badge(stateBadge(server.state)));
    setText(meaning, t(`server.meaning.${server.state}`));
    accept.hidden = server.state === 'accepted';
    refuse.hidden = server.state === 'rejected';
    for (const button of [accept, refuse, remove]) button.disabled = busy;
    fill(said, entry?.stage === 'failed' && banner('bad', decisionText(entry)));
  }

  return {
    el: h('div', {},
      caption(t('view.parts')),
      h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('server.registration')), meaning), state)),
      said,
      caption(t('server.identity')), print, h('p', { class: 'hint' }, t('server.compare')),
      caption(t('server.data')),
      group(facts.map(({ key, el }) => h('div', { class: 'row' }, h('span', { class: 'grow' }, t(`fact.${key}`)), el)))),
    actions: h('div', {}, remove, refuse, accept),
    update(now) {
      server = findServer(now, id);
      const texts = { ...server, role: t(`server.role.${server.role}`) };
      for (const { key, el } of facts) setText(el, texts[key]);
      if (print.dataset.of !== server.fingerprint) {
        print.dataset.of = server.fingerprint;
        fill(print, fingerprint(t('fingerprint.title'), server.fingerprint));
      }
      const entry = decisions.of(id);
      const next = `${server.state} ${entry?.stage} ${entry?.action} ${entry?.problem?.code}`;
      if (next === drawn) return;
      drawn = next;
      paint(entry);
    },
    stop: () => decisions.settle(),
  };
}

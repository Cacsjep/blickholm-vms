// The rules that say what is recorded: the list, switching one on or off, and the way to its form.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { failure, loading, pill, sign } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { ruleText } from '../does.js';
import { follow } from '../follow.js';
import { rowList } from './server-row.js';
import { ruleForm } from './rule-form.js';

const EVERY = 10_000;

export function rulesView(app) {
  const { acts } = app;
  let isShown = false;
  const other = h('div', {}, loading());
  const list = h('div', { class: 'group', role: 'list', 'aria-label': t('nav.rules') });
  const none = h('ak-empty', { heading: t('rules.none'), text: t('rules.none.why'), hidden: true });
  const draw = rowList(list, () => row());
  const add = pill(`${t('action.rule.add.label')}…`, () => ruleForm(app, null, reading.again), { kind: 'primary' });

  function row() {
    let rule = null;
    const name = h('span', { class: 'title' });
    const about = h('span', { class: 'sub' });
    const used = h('ak-switch', {});
    const edit = h('button', { class: 'pill icon', type: 'button', onclick: () => ruleForm(app, rule, reading.again) }, sign('cog'));
    const remove = h('button', { class: 'pill icon', type: 'button', onclick: () => act('rule.remove') }, sign('trash'));
    used.addEventListener('change', async (e) => {
      if (!await act('rule.set', { is_on: e.detail })) used.checked = rule.is_on;
    });
    const act = async (action, given) => {
      const isDone = await acts.press(action, rule, given);
      if (isDone) await reading.again();
      return isDone;
    };
    return {
      el: h('div', { class: 'row two', role: 'listitem' }, h('span', { class: 'grow' }, name, about), h('span', { class: 'pocket' }, used, edit, remove)),
      update(now) {
        rule = now;
        setText(name, rule.name);
        setText(about, ruleText(rule));
        used.checked = rule.is_on;
        used.setAttribute('label', t('rules.use', { name: rule.name }));
        for (const [button, key] of [[edit, 'set'], [remove, 'remove']]) {
          const label = `${t(`action.rule.${key}.label`)}: ${rule.name}`;
          button.setAttribute('aria-label', label);
          button.setAttribute('data-tip', label);
        }
      },
    };
  }

  const reading = follow(() => readOf('rule.list'), {
    every: EVERY,
    show(rules) {
      isShown = true;
      fill(other);
      draw(rules);
      none.hidden = rules.length > 0;
    },
    fail: (problem) => { if (!isShown) fill(other, failure(problem, () => reading.again())); },
  });

  return {
    el: h('div', {}, other, list, none),
    actions: h('div', {}, add),
    stop() {
      reading.stop();
      acts.settle();
    },
  };
}

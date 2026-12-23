// What records a camera and why: its rules, what of it is recorded, for how long and where.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { group, pill, pocket, value } from '../../../js/ui.js';
import { doesFacts, doesText, doesWarning, recordedOf } from '../does.js';
import { section } from './detail.js';
import { warnings } from './strips.js';

const RULES = 'rules';

/** What a camera does, a strip for each rule. With `toRules` each leads to the rules. */
export function doesList(toRules) {
  const el = group();
  let drawn = '';
  return {
    el,
    update(does) {
      const texts = does.length ? does.map(doesText) : [t('does.nothing')];
      const next = JSON.stringify(texts);
      if (next === drawn) return;
      drawn = next;
      fill(el, texts.map((text) => h('div', { class: 'row says' }, h('span', { class: 'grow' }, text), toRules && pocket(pill(t('nav.rules'), toRules)))));
    },
  };
}

/** `nameOf(stream, streams)`: what the page calls a stream. */
export function cameraRecording(app, nameOf) {
  const notes = warnings();
  const rules = doesList(() => app.go(RULES));
  const facts = [['recorded', 'camera.recorded'], ['records', 'camera.records'], ['days', 'action.storage.set.days.label'], ['storage', 'storage.title']].map(([key, label]) => {
    const text = value('');
    return { key, text, el: h('div', { class: 'row' }, h('span', { class: 'grow' }, t(label)), text) };
  });
  const kept = section(t('camera.kept'), null, group(facts.map(({ el }) => el)));
  return {
    el: h('div', { class: 'area-column' }, notes.el, section(t('camera.rules'), null, rules.el), kept),
    /** Gives whether something is not as a rule says. */
    update({ does, streams }) {
      const wrong = does.map(doesWarning).filter(Boolean);
      notes.update(wrong);
      rules.update(does);
      const recorded = recordedOf(streams, does);
      const all = { ...doesFacts(does), recorded: streams.filter(({ stream }) => recorded.has(stream.id)).map((one) => nameOf(one, streams)).join(', ') };
      for (const { key, text, el } of facts) {
        setText(text, all[key]);
        el.hidden = !all[key];
      }
      kept.hidden = !recorded.size;
      return wrong.length > 0 || does.some(({ stream, storage }) => !stream || !storage);
    },
  };
}

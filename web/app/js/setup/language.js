// The first step: the language, which counts at once.
import { h } from '../../../js/dom.js';
import { chooseLanguage, language as current, LANGUAGES, t } from '../../../js/lang.js';

export function language({ app }) {
  const choice = h('ak-radio', { label: t('foot.language'), value: current() }, LANGUAGES.map((name) => h('option', { value: name }, t(`language.${name}`))));
  choice.addEventListener('change', async (e) => {
    await chooseLanguage(e.detail);
    app.repaint();
  });
  return {
    el: h('div', {}, h('p', { class: 'lead' }, t('wizard.language.why')), choice),
    work: async () => true,
  };
}

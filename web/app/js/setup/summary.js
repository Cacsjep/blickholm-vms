// The last step: what will be done, then doing it. A failure goes to the step it belongs to.
import { fill, h } from '../../../js/dom.js';
import { errorText, language, t } from '../../../js/lang.js';
import { ask } from '../ask.js';
import { banner, group, pill, run, say, value } from '../../../js/ui.js';

const OF_THE_USER = ['user.name_invalid', 'user.password_weak'];

const fact = (label, text) => h('div', { class: 'row' }, h('span', { class: 'grow' }, label), value(text));

export function summary(wizard, entered) {
  const { app } = wizard;
  const said = h('div', { class: 'said' });

  function show(problem) {
    if (OF_THE_USER.includes(problem.code)) {
      wizard.fail('administrator', problem);
      return;
    }
    // Somebody else was faster: there is an administrator already, so the way on is to sign in.
    const done = problem.code === 'setup.not_needed';
    fill(said, banner('bad', errorText(problem), done && pill(t('signin.button'), () => app.toSignIn())));
  }

  return {
    el: h('div', {}, h('p', { class: 'lead' }, t('wizard.summary.why')),
      group(
        fact(t('foot.language'), t(`language.${language()}`)),
        fact(t('wizard.administrator'), entered.name),
        fact(t('signin.password'), t('wizard.password.entered'))),
      said),
    next: t('wizard.create'),
    async work() {
      let user = null;
      let failed = null;
      fill(said);
      await run(wizard.button, t('wizard.creating'), async () => {
        try {
          ({ user } = await ask('POST', '/api/setup', { name: entered.name, password: entered.password }));
        } catch (problem) {
          failed = problem;
        }
      });
      if (failed) {
        show(failed);
        return false;
      }
      Object.assign(entered, { password: '', again: '' });
      history.replaceState(null, '', `${location.pathname}${location.search}#/system`);
      app.enter(user);
      say(t('wizard.done'));
      return false;
    },
  };
}

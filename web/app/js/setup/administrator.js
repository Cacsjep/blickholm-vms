// The second step: the first administrator.
import { h, setText } from '../../../js/dom.js';
import { count, errorText, t } from '../../../js/lang.js';
import { nameField } from '../entry.js';
import { banner } from '../../../js/ui.js';
import { isAllowed, isName, LONGEST_NAME, SHORTEST, strength } from './strength.js';

export function administrator(wizard, entered) {
  const { problem } = entered;
  const ofName = problem?.code === 'user.name_invalid';
  const ofPassword = problem?.code === 'user.password_weak';
  const name = h('ak-field', { label: t('signin.name'), value: entered.name, maxlength: 200, error: ofName && errorText(problem) });
  const password = h('ak-field', { label: t('signin.password'), type: 'password', value: entered.password, maxlength: 1000, error: ofPassword && errorText(problem) });
  const again = h('ak-field', { label: t('wizard.again'), type: 'password', value: entered.again, maxlength: 1000 });
  const says = h('p', { class: 'hint strength', 'aria-live': 'polite' });

  function tell() {
    const now = strength(entered.password, entered.name);
    if (!now) setText(says, t('password.rule', { n: SHORTEST }));
    else setText(says, now.key === 'password.short' ? count(now.key, now.n) : t(now.key, { n: now.n }));
  }

  for (const [field, key] of [[name, 'name'], [password, 'password'], [again, 'again']]) {
    field.addEventListener('input', () => {
      entered[key] = field.value;
      field.error = '';
      tell();
    });
  }
  tell();

  function check() {
    entered.name = entered.name.trim();
    name.value = entered.name;
    name.error = isName(entered.name) ? '' : t(entered.name ? 'wizard.name.invalid' : 'wizard.name.missing', { n: LONGEST_NAME });
    password.error = isAllowed(entered.password) ? '' : t('error.user.password_weak');
    again.error = entered.again === entered.password ? '' : t('wizard.again.other');
    const wrong = [name, password, again].find((field) => field.error);
    wrong?.focus();
    return !wrong;
  }

  return {
    el: h('div', { class: 'fields' }, h('p', { class: 'lead' }, t('wizard.administrator.why')),
      problem && !ofName && !ofPassword && banner('bad', errorText(problem)),
      name, password, says, again),
    work: async () => check(),
    shown() {
      nameField(name, 'username', 'username');
      nameField(password, 'new-password', 'new-password');
      nameField(again, 'new-password-again', 'new-password');
      (ofPassword ? password : name).focus();
    },
  };
}

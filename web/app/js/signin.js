// The sign-in: name, password, and in place why it did not work or cannot work now.
import { fill, h, setText } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { ask } from './ask.js';
import { entry, nameField } from './entry.js';
import { banner, run } from '../../js/ui.js';

/** While the server is not ready it is asked again so often. */
const EVERY = 5_000;

/**
 * `given`: `name`: filled in already. `problem`: why an attempt failed. `unready`: why nobody can
 * come in now. `note`: the key of the text that says why the user is here. What changes is kept in
 * it, so that the same sign-in can be built again in another language.
 */
export function signIn(app, given = {}) {
  const { name = '', problem = null, unready = null, note = null } = given;
  let countdown = null;
  let asking = null;
  let stopped = false;
  const user = h('ak-field', { label: t('signin.name'), value: name, maxlength: 200 });
  const password = h('ak-field', { label: t('signin.password'), type: 'password', maxlength: 1000 });
  const said = h('div', { class: 'said' }, note && banner('info', t(note)));
  const down = h('div', { class: 'said' });
  const button = h('button', { class: 'pill primary', type: 'submit' }, t('signin.button'));
  const form = h('form', { novalidate: true, onsubmit: send }, down, said, user, password, button);

  user.addEventListener('input', () => { given.name = user.value; });

  async function send(e) {
    e.preventDefault();
    if (button.disabled) return;
    user.error = user.value.trim() ? '' : t('signin.name.missing');
    password.error = password.value ? '' : t('signin.password.missing');
    if (user.error || password.error) {
      (user.error ? user : password).focus();
      return;
    }
    clear();
    let answer = null;
    let failed = null;
    await run(button, t('signin.doing'), async () => {
      try {
        answer = await ask('POST', '/api/session', { name: user.value.trim(), password: password.value });
      } catch (why) {
        failed = why;
      }
    });
    if (stopped) return;
    if (failed) show(failed);
    else app.enter(answer.user);
  }

  function clear() {
    clearInterval(countdown);
    fill(said);
    Object.assign(given, { note: null, problem: null });
  }

  function show(why) {
    clear();
    given.problem = why;
    if (why.code === 'session.too_many_attempts') {
      wait(why);
      return;
    }
    fill(said, banner('bad', errorText(why)));
    if (why.code !== 'session.wrong_login') return;
    password.value = '';
    password.focus();
  }

  /** The server refuses until the time is over, so the button waits for it too. */
  function wait(why) {
    why.until ??= Date.now() + Number(why.values.seconds) * 1000;
    const { until } = why;
    const text = h('span', { 'aria-live': 'off' });
    const tick = () => {
      const seconds = Math.ceil((until - Date.now()) / 1000);
      button.disabled = seconds > 0;
      if (button.disabled) setText(text, errorText({ code: why.code, error: why.error, values: { seconds } }));
      else clear();
    };
    tick();
    if (!button.disabled) return;
    fill(said, h('ak-banner', { kind: 'warn' }, text));
    countdown = setInterval(tick, 1000);
  }

  let reason = null;
  function showDown(why) {
    if (reason !== why.code) fill(down, banner('warn', errorText(why)), h('p', { class: 'hint' }, t('signin.goes_on')));
    reason = why.code;
    given.unready = why;
    asking = setTimeout(look, EVERY);
  }

  /** Whether the server is ready by now. What is typed already is not taken away. */
  async function look() {
    try {
      const { needed } = await ask('GET', '/api/setup', undefined, { limit: EVERY });
      if (stopped) return;
      fill(down);
      given.unready = null;
      if (needed || !password.value) app.open();
    } catch (why) {
      if (!stopped) showDown(why);
    }
  }

  return {
    el: entry(app, form),
    shown() {
      nameField(user, 'username', 'username');
      nameField(password, 'password', 'current-password');
      (user.value ? password : user).focus();
      if (unready) showDown(unready);
      if (problem) show(problem);
    },
    stop() {
      stopped = true;
      clearInterval(countdown);
      clearTimeout(asking);
    },
  };
}

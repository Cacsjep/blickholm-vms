// The database of the management server: entering it and forgetting it.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { ask, fieldStrip, group, outcome, panel, pill, run } from '../../js/ui.js';

const FIELDS = ['host', 'port', 'name', 'user', 'password'];
/** Which field an error is about. The rules of the settings name it in the value `which`. */
const FIELD_OF = {
  'database.unreachable': 'host',
  'database.wrong_login': 'password',
  'database.not_found': 'name',
  'settings.port_out_of_range': 'port',
  'settings.port_zero': 'port',
};
/** The database is on the same computer in V1. */
const HERE = '127.0.0.1';
const FIELD_OF_WHICH = { 'database host': 'host', 'database name': 'name', 'database user': 'user' };

export function open(app) {
  const form = panel(() => call('GET', '/local/settings'), ({ database }) => entry(app, database, form));
  return {
    el: form.el,
    update(state) {
      if (form.failed && !state.failure) form.read();
    },
  };
}

function entry(app, database, form) {
  const disabled = !app.mayChange;
  const result = outcome();
  const start = { host: database?.host ?? HERE, port: String(database?.port ?? 5432), name: database?.name, user: database?.user };
  const strips = Object.fromEntries(FIELDS.map((name) => [name, fieldStrip({
    label: t(`database.${name}`),
    value: start[name],
    type: name === 'password' ? 'password' : 'text',
    placeholder: { host: HERE, password: database?.password_set && t('database.password.again') }[name],
    disabled,
    onenter: () => save.click(),
  })]));

  const save = pill(t('action.save'), () => run(save, t('database.trying'), async () => {
    result.clear();
    FIELDS.forEach((name) => strips[name].setError(''));
    const text = (name) => strips[name].field.value.trim();
    if (!/^\d{1,15}$/.test(text('port'))) {
      strips.port.setError(errorText({ code: 'settings.port_out_of_range', values: { given: text('port') } }));
      return;
    }
    const wanted = { host: text('host'), port: Number(text('port')), name: text('name'), user: text('user'), password: strips.password.field.value };
    try {
      await call('PUT', '/local/settings/database', wanted);
      result.ok(t('database.saved'));
      app.store.refresh();
    } catch (problem) {
      const field = FIELD_OF[problem.code] ?? FIELD_OF_WHICH[problem.values?.which];
      if (!field) return void result.bad(problem);
      strips[field].setError(errorText(problem));
      strips[field].field.focus();
    }
  }), { kind: 'primary', disabled });

  const forget = pill(t('database.forget'), async () => {
    const sure = await ask({ title: t('database.forget.ask', { name: database.name }), text: t('database.forget.text'), ok: t('database.forget.confirm') });
    if (!sure) return;
    await run(forget, t('database.forgetting'), async () => {
      try {
        await call('DELETE', '/local/settings/database');
        await app.store.refresh();
        await form.read();
      } catch (problem) {
        result.bad(problem);
      }
    });
  }, { disabled });

  return h('div', {}, group(FIELDS.map((name) => strips[name].el)),
    h('div', { class: 'acts' }, save, database && forget), result.el);
}

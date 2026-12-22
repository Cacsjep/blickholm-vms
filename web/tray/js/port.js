// The network port: another one is checked, saved, and counts after a restart.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { askRestart } from './restart.js';
import { fieldStrip, group, outcome, panel, pill, run } from '../../js/ui.js';

const FIELD_CODES = ['settings.port_out_of_range', 'settings.port_zero', 'node.port_in_use', 'node.port_not_allowed', 'node.port_unusable'];

export function open(app) {
  const form = panel(() => call('GET', '/local/settings'), (settings) => entry(app, settings));
  return {
    el: form.el,
    update(state) {
      if (form.failed && !state.failure) form.read();
    },
  };
}

function entry(app, settings) {
  const disabled = !app.mayChange;
  const result = outcome();
  const wanted = fieldStrip({ label: t('port.field'), value: String(settings.port), disabled, onenter: () => save.click() });
  const save = pill(t('action.save'), () => run(save, t('port.doing'), async () => {
    result.clear();
    const given = wanted.field.value.trim();
    if (!/^\d{1,15}$/.test(given)) {
      wanted.setError(errorText({ code: 'settings.port_out_of_range', values: { given } }));
      return;
    }
    try {
      const now = await call('PUT', '/local/settings/port', { port: Number(given) });
      await app.store.refresh();
      const port = String(now.port);
      if (now.restart_needed) result.ok(t(`port.saved.${app.kind}`, { port }), pill(t('restart.button'), () => askRestart(app)));
      else result.ok(t('port.same', { port }));
    } catch (problem) {
      if (FIELD_CODES.includes(problem.code)) wanted.setError(errorText(problem));
      else result.bad(problem);
    }
  }), { kind: 'primary', disabled });
  return h('div', {}, group(wanted.el), h('div', { class: 'acts' }, save), result.el);
}

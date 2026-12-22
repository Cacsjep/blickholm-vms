// Restarting the service: the question before it, and the way through it as steps.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { dateTime, errorText, t } from '../../js/lang.js';
import { findPart } from '../../js/health.js';
import { openLog } from './log.js';
import { stepList } from './steps.js';
import { ask, outcome, pill, run } from '../../js/ui.js';

const PATIENCE = 60_000;
const PAUSE = 700;

const pause = () => new Promise((done) => { setTimeout(done, PAUSE); });

let asking = false;

/** Asks once, also when the tray menu and the button want it at the same time. */
export async function askRestart(app) {
  if (asking || app.store.restarting) return;
  asking = true;
  const sure = await ask({ title: t('restart.ask'), text: t(`restart.effect.${app.kind ?? 'any'}`), ok: t('restart.confirm') });
  asking = false;
  if (sure) await runRestart(app);
}

/** Restarts and shows how far it is. The window closes only when it is known how it ended. */
export async function runRestart(app) {
  const steps = stepList(['asked', 'stopping', 'coming', 'running'].map((name) => t(`restart.step.${name}`)));
  const result = outcome();
  const close = h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': 'done', disabled: true }, t('action.close'));
  const folder = h('button', { slot: 'foot', class: 'pill', type: 'button', hidden: true, onclick: () => run(folder, t('log.folder.doing'), openLog) }, t('log.folder'));
  const dialog = h('ak-dialog', { label: t('restart.title'), fixed: true }, steps.el, result.el, folder, close);
  dialog.addEventListener('close', () => setTimeout(() => dialog.remove(), 400)); // after it has faded
  document.body.append(dialog);
  dialog.open();
  app.store.setRestarting(true);
  const well = await follow(app, steps, result);
  app.store.setRestarting(false);
  folder.hidden = well;
  close.disabled = false;
  close.focus();
}

/** Resolves to whether the service is back. */
async function follow({ store }, steps, result) {
  const before = store.state.status?.running_since;
  steps.set(0, 'now');
  try {
    await call('POST', '/local/restart');
  } catch (problem) {
    steps.set(0, 'bad');
    result.bad(problem);
    return false;
  }
  steps.set(0, 'done');
  steps.set(1, 'now');
  const end = Date.now() + PATIENCE;
  let missing = null;
  while (Date.now() < end) {
    await pause();
    const state = await store.refresh();
    if (state.failure) {
      if (!missing) {
        steps.set(1, 'done');
        steps.set(2, 'now');
      }
      missing = state.failure;
    } else if (state.status.running_since !== before) {
      for (const at of [1, 2, 3]) steps.set(at, 'done');
      const listener = findPart(state, 'listener');
      if (listener?.state === 'failed') result.warn(errorText(listener.why));
      else result.ok(t('restart.done', { when: dateTime(state.status.running_since) }));
      return true;
    }
  }
  steps.set(missing ? 2 : 1, 'bad');
  if (missing) result.warn(t('restart.not_back', { reason: errorText(missing) }));
  else result.warn(t('restart.not_stopped'));
  return false;
}

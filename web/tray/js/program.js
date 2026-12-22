// What only the tray program around this window can do.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { banner, pill, run, say, sayFailure } from '../../js/ui.js';

/** For a call that waits until a person answered a window of the system. */
export const PERSON_LIMIT = 600_000;

/** Says why the buttons below it are off and offers the way out, or nothing for an administrator. */
export function rightsNote(app) {
  if (app.mayChange) return null;
  const elevate = pill(t('rights.elevate'), () => run(elevate, t('rights.elevating'), async () => {
    try {
      await call('POST', '/tray/elevate', undefined, { limit: PERSON_LIMIT }); // this window then closes
    } catch (problem) {
      sayFailure(problem);
    }
  }));
  return h('div', { class: 'notes' }, banner('info', t('rights.needed'), elevate));
}

/** Opens the web page of the product in the browser. */
export function webPageButton(kind) {
  const button = pill(t('web.open'), () => run(button, t('web.opening'), async () => {
    try {
      await call('POST', '/tray/open-page');
    } catch (problem) {
      if (problem.status === 404) say(t('web.later'), 'warn');
      else sayFailure(problem);
    }
  }), { kind });
  return button;
}

// How sensitive a camera is to motion, with what moves right now beside it: motion begins where the bar reaches the line.
// A switch shows in the live picture where it changes, as the browser sees it (viewing/changes.js).
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, number, t } from '../../../js/lang.js';
import { banner } from '../../../js/ui.js';

const LEAST = 1;
const MOST = 100;

/** There is motion from this value on (`Sensitivity::threshold` of the recording server). */
const lineOf = (sensitivity) => MOST - sensitivity;

/** `camera()`: the camera as it is known. `changed()` reads it again. */
export function cameraMotion(app, camera, changed) {
  const { acts } = app;
  /** The user has it in the hand, or it is being stored. */
  let isHeld = false;
  let stored = null;
  /** The `Changes` of the live picture, once there is one. */
  let changes = null;
  const shown = h('ak-switch', { label: t('motion.show') });
  const slider = h('ak-slider', { label: t('action.motion.set.sensitivity.label'), min: LEAST, max: MOST });
  const bar = h('span', { class: 'moves-bar' });
  const line = h('span', { class: 'moves-line' });
  const scale = h('span', { class: 'moves', role: 'meter', 'aria-label': t('motion.now'), 'aria-valuemin': 0, 'aria-valuemax': MOST }, bar, line);
  const figure = h('span', { class: 'val' });
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const draw = (sensitivity) => {
    scale.style.setProperty('--line', `${lineOf(sensitivity)}%`);
    if (changes) changes.sensitivity = sensitivity;
  };

  shown.addEventListener('change', (e) => {
    e.stopPropagation();
    changes?.set(e.detail);
  });

  slider.addEventListener('input', () => {
    isHeld = true;
    draw(Number(slider.value));
  });
  slider.addEventListener('change', async (e) => {
    e.stopPropagation();
    isHeld = true;
    fill(said);
    const problem = await acts.save('motion.set', camera(), { sensitivity: Number(slider.value) });
    if (problem === undefined) await changed();
    isHeld = false;
    if (!problem) return;
    fill(said, banner('bad', errorText(problem)));
    show(stored);
  });

  function show(sensitivity) {
    slider.value = sensitivity;
    draw(sensitivity);
  }

  moved({ activity: null, isMotion: null });

  function moved({ activity, isMotion }) {
    scale.classList.toggle('on', isMotion === true);
    scale.style.setProperty('--moves', `${activity ?? 0}%`);
    if (activity === null) scale.removeAttribute('aria-valuenow');
    else scale.setAttribute('aria-valuenow', activity);
    setText(figure, activity === null ? t('motion.unknown') : number(Math.round(activity)));
  }

  return {
    el: h('div', {}, h('div', { class: 'group' },
      h('div', { class: 'row' }, h('span', { class: 'grow' }, t('action.motion.set.sensitivity.label')), slider),
      h('div', { class: 'row moving' }, h('span', { class: 'grow' }, t('motion.now')), scale, figure),
      h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('motion.show')), h('span', { class: 'sub' }, t('motion.show.about'))), shown)), said),
    moved,
    /** Before `update`, which hands over the sensitivity. */
    paintOn(next) {
      changes = next;
      changes.set(shown.checked);
      if (stored !== null) draw(Number(slider.value));
    },
    update(sensitivity) {
      stored = sensitivity;
      if (!isHeld) show(sensitivity);
    },
  };
}

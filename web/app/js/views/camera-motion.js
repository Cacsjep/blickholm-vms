// What counts as motion at a camera: how small a change is seen (sensitivity), and how much has to change (threshold).
// Beside them what moves right now: it is motion where the bar reaches the line, and the line is the threshold.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, number, t } from '../../../js/lang.js';
import { banner, group } from '../../../js/ui.js';
import { setBack } from '../form.js';
import { section } from './detail.js';

const LEAST = 1;
const MOST = 100;
/** What a camera begins with, as on the recording server. */
const USUAL = 50;
/** The recording server has no pictures to look at, so it goes by how large the frames are. */
const BY_SIZES = 'frame_sizes';

/** One of the two as a strip. It is stored when it is let go. `drawn(value)` runs with each step before that. */
function dial(key, { store, drawn }) {
  /** The user has it in the hand, or it is being stored. */
  let isHeld = false;
  let stored = USUAL;
  const label = t(`action.motion.set.${key}.label`);
  const slider = h('ak-slider', { label, min: LEAST, max: MOST });
  const back = setBack(label, number(USUAL), () => {
    show(USUAL);
    keep(USUAL);
  });
  const el = h('div', { class: 'row' }, h('span', { class: 'grow' }, label), back, slider);

  function show(value) {
    slider.value = value;
    draw(value);
  }

  function draw(value) {
    el.classList.toggle('changed', value !== USUAL);
    back.hidden = value === USUAL || slider.disabled;
    drawn(value);
  }

  async function keep(value) {
    isHeld = true;
    const isKept = await store({ [key]: value });
    isHeld = false;
    if (!isKept) show(stored);
  }

  slider.addEventListener('input', () => {
    isHeld = true;
    draw(Number(slider.value));
  });
  slider.addEventListener('change', (e) => {
    e.stopPropagation();
    keep(Number(slider.value));
  });
  return {
    el,
    setting: { key, label, el },
    get value() { return Number(slider.value); },
    set isOff(on) {
      slider.disabled = on;
      draw(Number(slider.value));
    },
    update(value) {
      stored = value;
      if (!isHeld) show(value);
    },
  };
}

/** `camera()`: the camera as it is known. `changed()` reads it again. */
export function cameraMotion(app, camera, changed) {
  /** The `Changes` of the live picture, once there is one. */
  let changes = null;
  let way = '';
  const bar = h('span', { class: 'moves-bar' });
  const line = h('span', { class: 'moves-line' });
  const scale = h('span', { class: 'moves', role: 'meter', 'aria-label': t('motion.now'), 'aria-valuemin': 0, 'aria-valuemax': MOST }, bar, line);
  const figure = h('span', { class: 'val' });
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const why = h('p', { class: 'hint', hidden: true });
  const place = h('div');

  async function store(given) {
    fill(said);
    const problem = await app.acts.save('motion.set', camera(), given);
    if (problem === undefined) await changed();
    if (problem) fill(said, banner('bad', errorText(problem)));
    return problem === undefined;
  }

  const sensitivity = dial('sensitivity', { store, drawn: (value) => { if (changes) changes.sensitivity = value; } });
  const threshold = dial('threshold', { store, drawn: (value) => scale.style.setProperty('--line', `${value}%`) });

  /** `by`: who decides. It stays as it was last said while nothing is said of it. */
  function paintWay(by, reason) {
    const next = JSON.stringify([by, reason]);
    if (!by || next === way) return;
    way = next;
    const isBySizes = by === BY_SIZES;
    threshold.isOff = isBySizes;
    line.hidden = isBySizes;
    why.hidden = !isBySizes;
    setText(why, isBySizes ? `${t('motion.by_sizes')} ${reason ? errorText(reason) : ''}`.trim() : '');
  }

  function moved({ activity, isMotion, by, reason }) {
    scale.classList.toggle('on', isMotion === true);
    scale.style.setProperty('--moves', `${activity ?? 0}%`);
    if (activity === null) scale.removeAttribute('aria-valuenow');
    else scale.setAttribute('aria-valuenow', activity);
    setText(figure, activity === null ? t('motion.unknown') : number(Math.round(activity)));
    paintWay(by, reason);
  }

  moved({ activity: null, isMotion: null });
  return {
    el: h('div', { class: 'bench' }, place, section(t('camera.motion'), null,
      group(sensitivity.el, threshold.el, h('div', { class: 'row moving' }, h('span', { class: 'grow' }, t('motion.now')), scale, figure)), why, said)),
    /** Where the live picture goes while this area is open. */
    place,
    moved,
    settings: [sensitivity.setting, threshold.setting],
    /** The marks in the picture follow the sensitivity from now on. */
    marks(next) {
      changes = next;
      changes.sensitivity = sensitivity.value;
    },
    update(now) {
      sensitivity.update(now.sensitivity);
      threshold.update(now.threshold);
    },
  };
}

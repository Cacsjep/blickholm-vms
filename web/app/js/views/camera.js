// A camera: its picture, what it does and why, how sensitive it is to motion, and its streams.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { caption, failure, loading, pill, pocket } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { doesText, doesWarning } from '../does.js';
import { follow } from '../follow.js';
import { noticeTexts, unprotected } from '../states.js';
import { cameraLive } from './camera-live.js';
import { cameraMotion } from './camera-motion.js';
import { cameraStreams } from './camera-streams.js';
import { retryButton, stateStrip, warnings } from './strips.js';

const EVERY = 3000;
/** What the streams do now comes from the recording server itself, which looks into its storages for it. */
const RUNNING_EVERY = 5000;
const RULES = 'rules';

export function cameraView(app, { id }) {
  const { acts, store: { things } } = app;
  const other = h('div', {}, loading());
  let drawn = '';
  let live = null;
  let isShown = false;
  let last = null;
  /** What each stream does now, by its id. Empty while the recording server does not say. */
  let running = new Map();

  /** The one it belongs to, from the last answer: what is tried again is always the device. */
  let device = null;
  const again = () => retryButton(acts, () => device, () => Promise.all([reading.again(), now.again()]));
  const state = stateStrip(t('view.parts'), again());
  const notes = warnings();
  const does = h('div', { class: 'group' });
  const motion = cameraMotion(app, () => things.sensor(id), () => reading.again());
  const streams = cameraStreams(app, () => reading.again(), again);
  const place = h('div');
  const well = h('div', { hidden: true }, place, state.el, notes.el, caption(t('camera.does')), does, caption(t('camera.motion')), motion.el, streams.el);

  function paintDoes(list) {
    const next = JSON.stringify(list);
    if (next === drawn) return;
    drawn = next;
    const strips = list.length ? list.map(doesText) : [t('does.nothing')];
    fill(does, strips.map((text) => h('div', { class: 'row says' }, h('span', { class: 'grow' }, text), pocket(pill(t('nav.rules'), () => app.go(RULES))))));
  }

  /** The picture comes with the first answer, because that says at which server the camera is. */
  function paintLive({ sensor, server }) {
    if (live) return;
    live = cameraLive({ camera: { id, name: sensor.name, server: server.id }, moved: motion.moved });
    fill(place, live.el);
    live.start();
  }

  function show(value) {
    isShown = true;
    last = value;
    ({ device } = value);
    fill(other);
    well.hidden = false;
    paintLive(value);
    // Without its device a camera gives nothing, so what is wrong there comes first.
    state.update(value.device_state.state === 'applied' ? value.state : value.device_state);
    notes.update([...noticeTexts(value.notices), ...value.does.map(doesWarning).filter(Boolean), ...unprotected(value.device)]);
    paintDoes(value.does);
    motion.update(value.sensitivity);
    paintStreams();
  }

  /** While the device itself has a problem, the camera's own state says so, and not each stream once more. */
  function paintStreams() {
    streams.update(last.streams, last.does, last.device_state.state === 'applied' ? running : new Map());
  }

  function showRunning(list) {
    running = new Map(list.map((one) => [one.stream, one]));
    if (last) paintStreams();
  }

  const reading = follow(() => readOf('sensor.show', id), {
    every: EVERY,
    show,
    // What was shown stays; the failure of the whole page says itself that it is old.
    fail: (problem) => { if (!isShown) fill(other, failure(problem, () => reading.again())); },
  });

  const now = follow(() => readOf('stream.state', id), {
    every: RUNNING_EVERY,
    show: (value) => showRunning(value.streams ?? []),
    // The page shows the last reported state then; why the server does not answer is said by the picture.
    fail: () => showRunning([]),
  });

  return {
    el: h('div', {}, other, well),
    stop() {
      reading.stop();
      now.stop();
      live?.stop();
      acts.settle();
    },
  };
}

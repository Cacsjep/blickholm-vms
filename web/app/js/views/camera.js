// A camera: how it is, its picture, what it does and why, how sensitive it is to motion, and its streams.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { failure, loading, pill, pocket } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { doesFacts, doesText, doesWarning } from '../does.js';
import { follow } from '../follow.js';
import { noticeTexts, unprotected } from '../states.js';
import { cameraLive } from './camera-live.js';
import { cameraMotion } from './camera-motion.js';
import { cameraStreams } from './camera-streams.js';
import { beside, detailTabs, headStrip, section } from './detail.js';
import { headState, retryButton, stateCause, warnings } from './strips.js';

const EVERY = 3000;
/** What the streams do now comes from the recording server itself, which looks into its storages for it. */
const RUNNING_EVERY = 5000;
const RULES = 'rules';
/** The tab with the picture. */
const OVERVIEW = 'overview';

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
  const head = headStrip();
  const cause = stateCause(again());
  const notes = warnings();
  const does = h('div', { class: 'group' });
  const motion = cameraMotion(app, () => things.sensor(id), () => reading.again());
  const streams = cameraStreams(app, () => reading.again(), again);
  const place = h('div');
  const tabs = detailTabs([
    { name: OVERVIEW, label: t('detail.overview'), el: beside(place, h('div', {}, section(t('camera.does'), null, does), section(t('camera.motion'), null, motion.el))) },
    { name: 'video', label: t('camera.video'), el: streams.video },
    { name: 'others', label: t('camera.others'), el: streams.others },
  ], () => paintLive());
  const well = h('div', { hidden: true }, cause.el, notes.el, tabs.el);

  function paintDoes(list) {
    const next = JSON.stringify(list);
    if (next === drawn) return;
    drawn = next;
    const strips = list.length ? list.map(doesText) : [t('does.nothing')];
    fill(does, strips.map((text) => h('div', { class: 'row says' }, h('span', { class: 'grow' }, text), pocket(pill(t('nav.rules'), () => app.go(RULES))))));
  }

  /** The picture comes with the first answer, because that says at which server the camera is, and only once its tab is open. */
  function paintLive() {
    const isOpen = tabs.open === OVERVIEW;
    live?.show(isOpen);
    if (live || !last || !isOpen) return;
    live = cameraLive({ camera: { id, name: last.sensor.name, server: last.server.id }, moved: motion.moved });
    motion.paintOn(live.changes);
    fill(place, live.el);
    live.start();
  }

  /** Until the camera itself was read, the head says what the tree knows. */
  function paintHead() {
    const known = last ? doesFacts(last.does) : {};
    head.update({
      icon: 'cctv', name: things.sensor(id)?.name ?? last.sensor.name, kind: t('camera.kind'), ...headState(last ? stateOf(last) : things.sensor(id).state),
      facts: last ? [
        [t('server.role.active'), last.server.name], [t('device.data'), last.device.name], [t('camera.records'), known.records],
        [t('action.storage.set.days.label'), known.days], [t('storage.title'), known.storage],
      ] : [],
    });
  }

  /** Without its device a camera gives nothing, so what is wrong there comes first. */
  const stateOf = ({ state, device_state: deviceState }) => (deviceState.state === 'applied' ? state : deviceState);

  function show(value) {
    isShown = true;
    last = value;
    ({ device } = value);
    fill(other);
    well.hidden = false;
    paintLive();
    paintHead();
    cause.update(stateOf(value));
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
    hasHead: true,
    el: h('div', {}, head.el, other, well),
    update: paintHead,
    stop() {
      tabs.stop();
      reading.stop();
      now.stop();
      live?.stop();
      acts.settle();
    },
  };
}

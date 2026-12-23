// A camera: how it is, and its areas: the picture with what it does, its streams, motion, what records it, its hardware.
import { fill, h } from '../../../js/dom.js';
import { count, t } from '../../../js/lang.js';
import { failure, loading } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { doesFacts, recordedOf } from '../does.js';
import { follow } from '../follow.js';
import { noticeTexts } from '../states.js';
import { areaList } from './areas.js';
import { cameraDevice } from './camera-device.js';
import { cameraLive } from './camera-live.js';
import { cameraMotion } from './camera-motion.js';
import { cameraRecording, doesList } from './camera-recording.js';
import { cameraStreams, streamName } from './camera-streams.js';
import { headStrip, section } from './detail.js';
import { finder } from './finder.js';
import { headState, retryButton, stateCause, warnings } from './strips.js';

const EVERY = 3000;
/** What the streams do now comes from the recording server itself, which looks into its storages for it. */
const RUNNING_EVERY = 5000;
/** Between two counts of the bytes of a stream has to lie so much time (ms), or they say little about its bit rate. */
const COUNTED = 2000;

export function cameraView(app, { id }) {
  const { acts, store: { things } } = app;
  const other = h('div', {}, loading());
  let live = null;
  let last = null;
  /** What each stream does now, by its id. Empty while the recording server does not say. */
  let running = new Map();
  /** The bytes of each stream when they were counted, `{ bytes, at, bits }`. */
  const counted = new Map();

  /** The one it belongs to, from the last answer: what is tried again is always the device. */
  let device = null;
  const again = () => retryButton(acts, () => device, () => Promise.all([reading.again(), now.again()]));
  const head = headStrip();
  const cause = stateCause(again());
  const notices = warnings();
  const does = doesList();
  const motion = cameraMotion(app, () => things.sensor(id), () => reading.again());
  const streams = cameraStreams(app, { changed: () => reading.again(), again, choose: (stream) => areas.go('streams', stream) });
  const recording = cameraRecording(app, streamName);
  const hardware = cameraDevice();
  const place = h('div');
  /** Where the live picture is, by the open area. */
  const places = { overview: place, motion: motion.place };

  const areas = areaList([
    { name: 'overview', label: t('detail.overview'), icon: 'home', el: h('div', { class: 'bench' }, place, section(t('camera.does'), null, does.el)) },
    { name: 'streams', label: t('area.streams'), icon: 'viewing', el: h('div', {}, notices.el, streams.el) },
    { name: 'motion', label: t('camera.motion'), icon: 'changes', el: motion.el },
    { name: 'recording', label: t('area.recording'), icon: 'folder', el: recording.el },
    { name: 'connection', label: t('area.connection'), icon: 'device', el: hardware.el },
  ], {
    above: finder(() => [
      ...motion.settings.map((one) => ({ ...one, place: t('camera.motion'), open: () => areas.go('motion') })),
      ...streams.settings().map((one) => ({ ...one, open: () => areas.go('streams', one.id) })),
    ]),
    opened,
  });
  const well = h('div', { hidden: true }, cause.el, areas.el);
  opened();

  function opened() {
    streams.open(areas.open === 'streams' ? areas.item : '');
    paintLive();
  }

  /** The picture comes with the first answer, because that says at which server the camera is. It goes along to the area that needs it. */
  function paintLive() {
    const spot = places[areas.open];
    live?.show(!!spot);
    if (!spot) live?.mark(false);
    if (!spot || !last) return;
    const isNew = !live;
    if (isNew) {
      live = cameraLive({ camera: { id, name: last.sensor.name, server: last.server.id }, moved: motion.moved });
      motion.marks(live.changes);
    }
    if (live.el.parentNode !== spot) spot.append(live.el);
    live.mark(areas.open === 'motion');
    if (isNew) live.start();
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
    last = value;
    ({ device } = value);
    fill(other);
    well.hidden = false;
    paintLive();
    paintHead();
    const state = stateOf(value);
    cause.update(state);
    does.update(value.does);
    motion.update(value);
    const { sensitivity, threshold } = value;
    const { records, days } = doesFacts(value.does);
    areas.update('overview', headState(state).state.text);
    areas.update('motion', t('area.motion.state', { sensitivity, threshold }));
    areas.update('recording', [records, days].filter(Boolean).join(', '), recording.update(value));
    areas.update('connection', value.device.address, hardware.update(value));
    paintStreams();
  }

  /** While the device itself has a problem, the camera's own state says so, and not each stream once more. */
  function paintStreams() {
    const said = noticeTexts(last.notices);
    notices.update(said);
    const isBad = streams.update(last.streams, last.does, last.device_state.state === 'applied' ? running : new Map());
    const text = t('area.streams.state', { streams: count('area.streams.count', last.streams.length), n: recordedOf(last.streams, last.does).size });
    areas.update('streams', text, isBad || said.length > 0);
  }

  /** The bits a second of a stream, from its bytes now and before. */
  function bitsOf({ stream, bytes }) {
    const at = performance.now();
    const before = counted.get(stream);
    if (before && at - before.at < COUNTED) return before.bits;
    const bits = before && bytes >= before.bytes ? ((bytes - before.bytes) * 8000) / (at - before.at) : 0;
    counted.set(stream, { bytes, at, bits });
    return bits;
  }

  function showRunning(list) {
    running = new Map(list.map((one) => [one.stream, { ...one, bits: bitsOf(one) }]));
    if (last) paintStreams();
  }

  const reading = follow(() => readOf('sensor.show', id), {
    every: EVERY,
    show,
    // What was shown stays; the failure of the whole page says itself that it is old.
    fail: (problem) => { if (!last) fill(other, failure(problem, () => reading.again())); },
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
      areas.stop();
      reading.stop();
      now.stop();
      live?.stop();
      acts.settle();
    },
  };
}

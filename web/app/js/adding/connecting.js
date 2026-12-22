// The last step of adding a camera: the recording server signs in at it and reads it. Then what was found, and what
// each camera does and why.
import { fill, h, setText } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { badge, banner, caption, pill, run } from '../../../js/ui.js';
import { readOf } from '../act.js';
import { again } from '../devices.js';
import { allDoes, doesWarning } from '../does.js';
import { follow } from '../follow.js';
import { keyOf } from '../nodes/registry.js';
import { stepText, thingBadge, unprotected } from '../states.js';
import { each } from '../things.js';
import { warnings } from '../views/strips.js';

const EVERY = 1500;

/** A camera that was found, with its own state: of several each is as it is. */
function found({ sensor, state, does }) {
  const notes = warnings();
  notes.update(does.map(doesWarning).filter(Boolean));
  return h('div', {}, h('div', { class: 'row two' },
    h('span', { class: 'grow' }, h('span', { class: 'title' }, sensor.name), h('span', { class: 'sub' }, allDoes(does))),
    h('span', { class: 'pocket' }, badge(thingBadge(state)))), state.state === 'failed' && h('p', { class: 'hint bad' }, errorText(state.error)), notes.el);
}

export function connecting(wizard, entered) {
  const { app } = wizard;
  const { things } = app.store;
  const { id } = entered.device;
  const now = h('div', { 'aria-live': 'polite' });
  const open = warnings();
  const cameras = h('div');
  let drawn = '';
  let isStopped = false;

  const retry = pill(t('action.again'), () => run(retry, t('view.step.connect'), async () => {
    await again(app.acts, things.device(id) ?? entered.device);
    reading.again();
  }));

  function paint(device) {
    if (!device) {
      fill(now, banner('bad', t('error.device.not_found')));
      return;
    }
    const { state } = device;
    const next = JSON.stringify(state);
    if (next === drawn) return;
    drawn = next;
    if (state.state === 'failed') fill(now, banner('bad', errorText(state.error), retry));
    else if (state.state === 'applied') fill(now);
    else fill(now, h('div', { class: 'row' }, h('ak-spinner', { label: state.state === 'applying' ? stepText(state.step) : t('adding.waiting', { server: wizard.server.name }) })));
  }

  /** The cameras are read when the device itself is ready, also when one of its cameras is not. */
  async function readCameras() {
    const sensors = await readOf('device.children', id);
    const shown = new Map();
    await each(sensors, async (sensor) => {
      const value = await readOf('sensor.show', sensor.id).catch(() => null);
      if (value) shown.set(sensor.id, value);
      things.put('sensor', sensor);
    }, () => !isStopped);
    return sensors.map((sensor) => shown.get(sensor.id)).filter(Boolean);
  }

  let last = '';
  function paintCameras(list) {
    const next = JSON.stringify(list.map(({ sensor, state, does }) => [sensor, state, does]));
    if (next === last) return;
    last = next;
    fill(cameras, list.length > 0 && [caption(t('device.cameras')), h('div', { class: 'group' }, list.map(found))]);
  }

  const reading = follow(async () => {
    const device = await things.follow(id);
    return { device, list: device?.seen?.way || device?.state.state === 'applied' ? await readCameras() : [] };
  }, {
    every: EVERY,
    show({ device, list }) {
      paint(device);
      open.update(device ? unprotected(device) : []);
      paintCameras(list);
      // What works already is changed in its view.
      wizard.back.hidden = device?.state.state === 'applied';
      setText(wizard.button, t(device?.state.state === 'applied' ? 'adding.finish' : 'action.close'));
    },
    fail: (problem) => { drawn = ''; fill(now, banner('bad', errorText(problem))); },
  });

  return {
    el: h('div', {}, now, open.el, cameras),
    next: t('action.close'),
    async work() {
      wizard.close();
      if (things.device(id)) app.go(keyOf({ kind: 'device', id }));
      return false;
    },
    stop() {
      isStopped = true;
      reading.stop();
    },
  };
}

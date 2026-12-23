// The steps of adding a camera in which something is entered, and the summary that sends it.
import { fill, h } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { banner, group, run } from '../../../js/ui.js';
import { make, readOf } from '../act.js';
import { DRIVERS, loginFields, nameField, placeFields, PLACES } from '../devices.js';
import { editor } from '../form.js';
import { fact } from '../views/strips.js';
import { searchPart } from './search.js';

const KEYS = { address: ['address', 'port', 'path', 'name'], login: ['login', 'password'] };

/** A step that is a form. What is typed is kept in `entered`, so going back loses nothing. */
function formStep(name, fields, entered) {
  const { problem } = entered;
  const form = editor(fields, { isNew: true, places: PLACES, save: async () => undefined });
  form.update(Object.fromEntries(KEYS[name].map((key) => [key, entered[key]])));
  const keep = () => Object.assign(entered, Object.fromEntries(KEYS[name].map((key) => [key, form.values()[key]])));
  return {
    el: h('div', {}, h('p', { class: 'why' }, t(`adding.${name}.why`)), form.el),
    async work() {
      keep();
      return form.check();
    },
    shown() {
      if (problem) form.say(problem);
      else form.el.querySelector('input')?.focus();
    },
    stop: keep,
  };
}

export function driver(wizard, entered) {
  const choice = h('ak-radio', { label: t('action.device.add.driver.label'), value: entered.driver }, DRIVERS.map((one) => h('option', { value: one }, t(`driver.${one}`))));
  choice.addEventListener('change', (e) => {
    e.stopPropagation();
    entered.driver = e.detail;
  });
  return { el: h('div', {}, h('p', { class: 'why' }, t('adding.driver.why')), choice), work: async () => true };
}

/** As many characters as the service takes for a name. */
const LONGEST_NAME = 64;

/** What a camera calls itself, as a name: one line without signs that nobody sees or that turn the text round. */
const nameFrom = (text) => [...(text ?? '').replace(/[\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '').replace(/[\s\p{Cc}]+/gu, ' ').trim()].slice(0, LONGEST_NAME).join('').trim();

/** Where the camera is: typed, or taken from what the recording server finds in its network. */
export function address(wizard, entered) {
  const place = h('div');
  let form;
  const draw = () => {
    form = formStep('address', [...placeFields(entered.driver), nameField({ needed: false, placeholder: t('adding.name.none') })], entered);
    fill(place, form.el);
  };
  draw();
  const found = searchPart(wizard.search, entered, ({ driver: way, address: at, port, name }) => {
    form.stop();
    // A name that a person typed stays.
    const isFree = !entered.name.trim() || entered.name === entered.suggested;
    if (isFree) entered.suggested = nameFrom(name);
    Object.assign(entered, { driver: way, address: at, port: port ?? 0, ...(isFree && { name: entered.suggested }) });
    draw();
  });
  place.addEventListener('input', () => {
    form.stop();
    found.mark();
  });
  return { el: h('div', {}, place, found.el), work: () => form.work(), shown: () => form.shown(), stop: () => form.stop() };
}

export const login = (wizard, entered) => formStep('login', loginFields({ isNew: true }), entered);

/** The step in which what an error is about was entered. */
const stepOf = ({ code }) => Object.keys(KEYS).find((name) => KEYS[name].includes(PLACES[code]));

export function summary(wizard, entered) {
  const { app, server } = wizard;
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const isRtsp = entered.driver === 'rtsp';

  /** After a failure the device is there already: then it is changed, or made anew when it is spoken to in another way. */
  async function send() {
    const { address: place, port, login: user, password } = entered;
    const given = { address: place.trim(), port, login: user.trim(), ...(password && { password }), ...(isRtsp && { path: entered.path.trim() }) };
    const name = entered.name.trim();
    const { device } = entered;
    if (device && device.driver === entered.driver) {
      entered.device = { ...device, ...await readOf('device.set', device.id, { ...given, ...(name && { name }) }) };
    } else {
      if (device) {
        await readOf('device.remove', device.id);
        app.store.things.drop(device.id);
        entered.device = null;
      }
      entered.device = await make('device.add', { driver: entered.driver, ...given, ...(name && { name }) }, server.id);
    }
    app.store.things.put('device', { ...entered.device, state: { state: 'waiting' } });
  }

  return {
    el: h('div', {}, h('p', { class: 'why' }, t('adding.summary.why', { server: server.name })), group(
      fact(t('action.device.add.driver.label'), t(`driver.${entered.driver}`)),
      fact(t('action.device.add.address.label'), entered.address.trim()),
      entered.port ? fact(t('action.device.add.port.label'), String(entered.port)) : null,
      isRtsp ? fact(t('action.device.add.path.label'), entered.path.trim()) : null,
      fact(t('action.device.add.name.label'), entered.name.trim() || entered.address.trim()),
      fact(t('action.device.add.login.label'), entered.login.trim() || t('device.login.none'))), said),
    next: t('action.device.add.label'),
    async work() {
      let problem = null;
      fill(said);
      await run(wizard.button, t('adding.sending'), () => send().catch((why) => { problem = why; }));
      if (!problem) return true;
      const step = stepOf(problem);
      if (step) wizard.fail(step, problem);
      else fill(said, banner('bad', errorText(problem)));
      return false;
    },
  };
}

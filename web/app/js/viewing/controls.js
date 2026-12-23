// The foot of the archive: the timeline, and below it Play with the jumps to both sides.
import '../../../kit/elements/pick.js';
import { h } from '../../../js/dom.js';
import { errorText, t } from '../../../js/lang.js';
import { say } from '../../../js/ui.js';
import { iconButton } from './tools.js';
import { playDial } from './dial.js';
import { neighbour, pastGap } from './recorded.js';
import { NEWEST, SPEEDS } from './session.js';
import { Timeline } from './timeline.js';

const SECOND = 1000;
const JUMPS = { '10s': 10 * SECOND, '1m': 60 * SECOND, '10m': 600 * SECOND, '1h': 3600 * SECOND, '1d': 86_400 * SECOND };
/** The jump that the keys do. */
const SHORT = '10s';
const STORE = 'bh.viewing.jump';
/** A key held down jumps many times; where there are recordings is asked for after the last one. */
const REST = 200;

const two = (number) => String(number).padStart(2, '0');

/** A time as the kit's date field has it: on the clock of the reader, without a zone. */
function localText(ms) {
  const at = new Date(ms);
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}T${two(at.getHours())}:${two(at.getMinutes())}`;
}

export class Controls {
  #session;
  #cameras;
  #player;
  #timeline;
  #speed = 1;
  #isBack = false;
  #jump = kept();
  /** Another number with every movement: the answer to an older one moves nothing. */
  #moves = 0;
  #pick = h('ak-date', { class: 'tl-pick', type: 'datetime', required: true, label: t('archive.pick') });
  #back = iconButton('backward', t('archive.backward'), () => this.#turn(), { 'aria-pressed': 'false' });
  #dial = playDial({ onPlay: () => this.toggle(), onSpeed: (speed) => this.#setSpeed(speed) });
  #jumps;
  el;

  /** `cameras()`: those with a row, `{ id, name }`. `player()`: the one that steps are taken with, or null. */
  constructor({ session, cameras, player }) {
    this.#session = session;
    this.#cameras = cameras;
    this.#player = player;
    this.#timeline = new Timeline({ now: session.now, seek: (time, exact) => this.#go(time, exact), latest: () => this.latest() });
    this.#timeline.button.addEventListener('click', () => this.#openPick());
    this.#timeline.button.after(this.#pick);
    this.#pick.addEventListener('change', (e) => {
      e.stopPropagation();
      if (e.detail) this.#go(new Date(e.detail).getTime());
    });
    this.#pick.addEventListener('close', () => this.#timeline.button.focus({ preventScroll: true }));
    this.#jumps = h('ak-menu', { class: 'small', label: t('archive.jump.length'), text: t(`archive.jump.${this.#jump}`), icon: 'down', align: 'end' });
    this.#jumps.options = this.#jumpOptions();
    this.#jumps.addEventListener('select', (e) => this.#choose(e.detail));
    const middle = [
      iconButton('previous', t('archive.previous'), () => this.neighbour(true)),
      iconButton('jumpback', t('archive.jump.back'), () => this.jump(-1)),
      iconButton('stepback', t('archive.step.back'), () => this.step(-1)),
      this.#dial.el,
      iconButton('stepon', t('archive.step.on'), () => this.step(1)),
      iconButton('jumpon', t('archive.jump.on'), () => this.jump(1)),
      iconButton('following', t('archive.next'), () => this.neighbour(false)),
    ];
    this.el = h('div', { class: 'vw-bar' }, this.#timeline.el,
      h('div', { class: 'vw-row' }, h('div', { class: 'vw-ctl left' }, this.#back), h('div', { class: 'vw-ctl mid' }, middle),
        h('div', { class: 'vw-ctl right' }, this.#jumps, iconButton('newest', t('archive.newest'), () => this.latest()))));
    this.changed();
  }

  /** The session plays, stands or has another speed. */
  changed() {
    const { speed, isPlaying } = this.#session;
    if (isPlaying) {
      this.#speed = Math.abs(speed);
      this.#isBack = speed < 0;
    }
    this.#back.setAttribute('aria-pressed', String(this.#isBack));
    this.#dial.paint({ isPlaying, speed: this.#speed, isBack: this.#isBack });
  }

  follow() { this.#timeline.follow(); }

  /** Other cameras, or another cell is selected. */
  rows(chosen) {
    this.#timeline.cameras(this.#cameras());
    this.#timeline.choose(chosen);
  }

  stop() {
    this.#moves += 1;
    this.#timeline.stop();
  }

  // ---------- what the buttons and keys do

  toggle() {
    if (this.#session.isPlaying) this.#session.pause();
    else this.#session.play(this.#isBack ? -this.#speed : this.#speed);
  }

  /** The next faster (1) or slower (-1) speed. */
  faster(by) {
    const at = SPEEDS.indexOf(this.#speed) + by;
    if (SPEEDS[at]) this.#setSpeed(SPEEDS[at]);
  }

  step(direction) {
    const player = this.#player();
    this.#moves += 1;
    if (player) this.#session.step(direction, player);
  }

  latest() { this.#go(Date.now() - NEWEST); }

  /** The start of the first recording. */
  first() { this.#find(() => neighbour(this.#ids, 0, false), 'archive.none'); }

  neighbour(isBack) {
    this.#find(() => neighbour(this.#ids, this.#session.now(), isBack), isBack ? 'archive.no_previous' : 'archive.no_next');
  }

  /** On (1) or back (-1) by the chosen length, and past a gap that it would end in. */
  async jump(direction, length = this.#jump) {
    const to = this.#session.now() + direction * JUMPS[length];
    if (to > Date.now() - NEWEST) {
      this.latest();
      return;
    }
    const move = this.#go(to);
    await new Promise((done) => { setTimeout(done, REST); });
    if (move !== this.#moves || !this.#ids.length) return;
    try {
      const past = await pastGap(this.#ids, to, direction < 0);
      if (move === this.#moves && past !== null) this.#go(past);
    } catch {
      // Where there are recordings is not known, so it stays where it went. The timeline says why.
    }
  }

  jumpShort(direction) { return this.jump(direction, SHORT); }

  get #ids() { return this.#cameras().map(({ id }) => id); }

  #go(time, exact = true) {
    this.#moves += 1;
    this.#session.seek(Math.max(0, time), exact);
    return this.#moves;
  }

  async #find(look, none) {
    if (!this.#ids.length) return;
    this.#moves += 1;
    const move = this.#moves;
    try {
      const time = await look();
      if (move !== this.#moves) return;
      if (time === null) say(t(none), 'warn');
      else this.#go(time);
    } catch (problem) {
      if (move === this.#moves) say(errorText(problem), 'bad');
    }
  }

  #setSpeed(speed) {
    this.#speed = speed;
    if (this.#session.isPlaying) this.#session.play(this.#isBack ? -speed : speed);
    else this.changed();
  }

  #turn() {
    this.#isBack = !this.#isBack;
    if (this.#session.isPlaying) this.#session.play(this.#isBack ? -this.#speed : this.#speed);
    else this.changed();
  }

  #jumpOptions() {
    return Object.keys(JUMPS).map((value) => ({ value, label: t(`archive.jump.${value}`), icon: value === this.#jump ? 'check' : '' }));
  }

  #choose(length) {
    this.#jump = length;
    try { localStorage.setItem(STORE, length); } catch { /* storage is off */ }
    this.#jumps.setAttribute('text', t(`archive.jump.${length}`));
    this.#jumps.options = this.#jumpOptions();
  }

  #openPick() {
    this.#pick.value = localText(this.#session.now());
    this.#pick.setAttribute('max', localText(Date.now()));
    this.#pick.open();
  }
}

function kept() {
  try {
    const length = localStorage.getItem(STORE);
    return Object.hasOwn(JUMPS, length) ? length : '10m';
  } catch {
    return '10m';
  }
}

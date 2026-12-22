// Play and pause with the speed as an arc round it: from the slowest at the left to the fastest at the right,
// the number in the opening below. Play is always play and pause.
import { fill, h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { SPEEDS } from './session.js';

const FROM = -140; // degrees from the top, clockwise
const PART = 280 / SPEEDS.length;
const SVG = 'http://www.w3.org/2000/svg';
/** A touchpad turns many times in a moment. */
const TURN_EVERY = 90;

export const speedText = (speed) => ({ 0.25: '¼×', 0.5: '½×' }[speed] ?? `${speed}×`);

function shape(tag, attributes, ...kids) {
  const el = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value);
  el.append(...kids);
  return el;
}

const point = (degrees, radius) => {
  const angle = ((degrees - 90) * Math.PI) / 180;
  return `${(28 + radius * Math.cos(angle)).toFixed(2)} ${(28 + radius * Math.sin(angle)).toFixed(2)}`;
};
const arc = (radius, from, to) => `M${point(from, radius)}A${radius} ${radius} 0 0 1 ${point(to, radius)}`;

/** `onPlay()` at a press of Play, `onSpeed(speed)` when another speed was chosen. `paint({ isPlaying, speed, isBack })`. */
export function playDial({ onPlay, onSpeed }) {
  let speed = 1;
  let shown = '';
  let isDragging = false;
  let turned = 0;
  let now = '';
  const choose = (next) => { if (next !== speed) onSpeed(next); };
  const by = (step) => choose(SPEEDS[Math.max(0, Math.min(SPEEDS.length - 1, SPEEDS.indexOf(speed) + step))]);
  // Each part is a thin line, and an unseen broad one that takes the press.
  const parts = SPEEDS.map((_, at) => {
    const from = FROM + at * PART;
    return shape('g', {}, shape('path', { class: 'hit', d: arc(27, from, from + PART) }), shape('path', { class: 'arc', d: arc(24.5, from + 5, from + PART - 5) }));
  });
  const play = h('button', { class: 'vw-play', type: 'button', onclick: () => onPlay() });
  const figure = h('button', { class: 'vw-dial-n', type: 'button', onclick: () => choose(1) });
  const ring = h('span', { class: 'vw-arc', role: 'slider', tabindex: 0, 'aria-label': t('archive.speed'), 'aria-valuemin': 0, 'aria-valuemax': SPEEDS.length - 1 },
    shape('svg', { viewBox: '0 0 56 56', 'aria-hidden': 'true' }, ...parts));
  const el = h('div', { class: 'vw-dial', role: 'group', 'aria-label': t('archive.play_speed') }, ring, play, figure);

  const partAt = (e) => {
    const { left, top, width, height } = el.getBoundingClientRect();
    const degrees = (Math.atan2(e.clientX - (left + width / 2), top + height / 2 - e.clientY) * 180) / Math.PI;
    return Math.max(0, Math.min(SPEEDS.length - 1, Math.floor((degrees - FROM) / PART)));
  };
  /** The part under the pointer, and its speed in place of the one that is set. */
  const pointAt = (at) => {
    parts.forEach((part, each) => part.classList.toggle('at', each === at));
    setText(figure, at === null ? now : speedText(SPEEDS[at]));
  };
  ring.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    isDragging = true;
    ring.setPointerCapture(e.pointerId);
    choose(SPEEDS[partAt(e)]);
  });
  ring.addEventListener('pointermove', (e) => {
    if (isDragging) choose(SPEEDS[partAt(e)]);
    pointAt(partAt(e));
  });
  for (const end of ['pointerup', 'pointercancel']) ring.addEventListener(end, () => { isDragging = false; });
  ring.addEventListener('pointerleave', () => pointAt(null));
  // Up and down only: left and right stay one picture back and on.
  ring.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    by(e.key === 'ArrowUp' ? 1 : -1);
  });
  el.addEventListener('wheel', (e) => {
    e.preventDefault();
    if (performance.now() - turned < TURN_EVERY || !e.deltaY) return;
    turned = performance.now();
    by(e.deltaY < 0 ? 1 : -1);
  }, { passive: false });

  return {
    el,
    paint({ isPlaying, speed: next, isBack }) {
      const key = `${isPlaying} ${next} ${isBack}`;
      if (key === shown) return;
      shown = key;
      speed = next;
      const label = t(isPlaying ? 'archive.pause' : 'archive.play');
      fill(play, h('ak-icon', { name: isPlaying ? 'pause' : 'play' }));
      play.setAttribute('data-tip', label);
      play.setAttribute('aria-label', label);
      const at = SPEEDS.indexOf(speed);
      parts.forEach((part, each) => part.classList.toggle('on', each <= at));
      el.classList.toggle('other', speed !== 1 || isBack);
      now = `${isBack ? '−' : ''}${speedText(speed)}`;
      setText(figure, now);
      figure.setAttribute('data-tip', t(speed === 1 ? 'archive.speed.keys' : 'archive.speed.normal'));
      figure.setAttribute('aria-label', t('archive.speed.is', { speed: now }));
      ring.setAttribute('aria-valuenow', at);
      ring.setAttribute('aria-valuetext', now);
    },
  };
}

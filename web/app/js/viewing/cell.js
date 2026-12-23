// One cell with a camera: the picture with its tools, and the player behind it.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { sign } from '../../../js/ui.js';
import { ArchivePlayer } from './archive-player.js';
import { Beside } from './beside.js';
import { Face, problemState } from './face.js';
import { LivePlayer } from './live.js';
import { Zoom } from './zoom.js';

export function iconButton(icon, label, onclick, { kind = 'pill icon small', ...more } = {}) {
  return h('button', { class: kind, type: 'button', 'aria-label': label, 'data-tip': label, onclick, ...more }, sign(icon));
}

/** Another icon and name for a button that has them already. */
export function renameButton(button, icon, label) {
  fill(button, sign(icon));
  button.setAttribute('aria-label', label);
  button.setAttribute('data-tip', label);
}

/** `state`: see `sound` of Beside. Draws only what is another, so a tooltip stays while it is read. */
function paintTool(button, { isThere, isOn, isBad, text }, icon) {
  const next = JSON.stringify([isThere, isOn, isBad, text]);
  if (button.dataset.state === next) return;
  button.dataset.state = next;
  button.hidden = !isThere;
  button.classList.toggle('on', isOn);
  button.classList.toggle('bad', isBad);
  button.setAttribute('aria-pressed', String(isOn));
  renameButton(button, icon, text);
}

export class Cell {
  player = null;
  camera;
  #connections;
  #session = null;
  #isGone = false;
  #isListCut = false;
  #isPaused = false;
  #face;
  #zoom;
  #enlarge;
  #beside;
  #sound;
  #objects;
  el;

  /** `enlarge()` and `remove()` run when the reader presses the tools of the cell, `sounds()` before its sound is switched on. */
  constructor({ camera, connections, enlarge, remove, sounds }) {
    this.camera = camera;
    this.#connections = connections;
    this.#face = new Face(camera.name, (width) => this.player?.resize?.(width));
    this.#enlarge = iconButton('enlarge', t('view.enlarge'), enlarge, { kind: 'vw-tool' });
    this.#beside = new Beside({ face: this.#face, changed: () => this.#paintTools() });
    this.#sound = iconButton('soundoff', t('view.sound.on'), () => {
      const on = !this.#beside.sound.isOn;
      if (on) sounds();
      this.#beside.set('sound', on);
    }, { kind: 'vw-tool', hidden: true });
    this.#objects = iconButton('objects', t('view.objects.show'), () => this.#beside.set('metadata', !this.#beside.objects.isOn), { kind: 'vw-tool', hidden: true });
    this.el = h('div', { class: 'vw-cell', tabindex: 0, role: 'group', 'aria-label': camera.name }, this.#face.el,
      h('div', { class: 'vw-tools' }, this.#sound, this.#objects, this.#enlarge, iconButton('close', t('view.remove'), remove, { kind: 'vw-tool' })));
    this.#zoom = new Zoom({ box: this.el, canvas: this.#face.canvas, over: this.#face.over, changed: (scale) => this.#zoomed(scale) });
  }

  get isZoomed() { return this.#zoom.isZoomed; }
  resetZoom() { this.#zoom.reset(); }

  /** A zoomed picture needs a stream with more pixels. */
  #zoomed(scale) {
    this.#face.zoom = scale;
    this.player?.resize?.(Math.round(this.#face.width * scale));
  }

  large(on) {
    this.el.classList.toggle('big', on);
    renameButton(this.#enlarge, on ? 'shrink' : 'enlarge', t(on ? 'view.shrink' : 'view.enlarge'));
  }

  /** Begins anew, live or with the recordings on the clock of `session`. The cell has to be in the page, so that its size is known. */
  start(session = null) {
    this.#end();
    this.#session = session;
    this.#face.forget();
    const { camera } = this;
    if (camera.server && !this.#isGone) {
      const given = { camera, connection: this.#connections.of(camera.server), face: this.#face, changed: () => this.paint(), beside: this.#beside };
      this.player = session ? new ArchivePlayer({ ...given, clock: session.clock }) : new LivePlayer(given);
      session?.add(this.player);
      if (this.#isPaused) this.player.pause?.(true);
    }
    this.paint();
  }

  /** Nobody sees the page. */
  pause(on) {
    this.#isPaused = on;
    this.player?.pause?.(on);
  }

  /** The camera as the management server knows it now, or null when it is not in the list. `isListCut`: there are more than the list has. */
  update(camera, isListCut) {
    this.#isListCut = isListCut;
    const isGone = !camera;
    const isMoved = isGone !== this.#isGone || (camera && camera.server !== this.camera.server);
    this.#isGone = isGone;
    if (camera) {
      this.camera = camera;
      this.#face.name(camera.name);
      this.el.setAttribute('aria-label', camera.name);
    }
    if (isMoved) this.start(this.#session);
  }

  /** Another cell sounds now. */
  mute() { this.#beside.set('sound', false); }

  #paintTools() {
    const { sound, objects } = this.#beside;
    paintTool(this.#sound, sound, sound.isOn ? 'sound' : 'soundoff');
    paintTool(this.#objects, objects, 'objects');
  }

  /** Draws how things are. Also runs now and then, for what is counted down. */
  paint() {
    this.#paintTools();
    if (!this.player) {
      this.#face.marks();
      const gone = this.#isListCut ? 'view.not_listed' : 'view.gone';
      this.#face.show(problemState({ code: this.#isGone ? gone : 'view.no_server' }));
      return;
    }
    this.#face.marks(this.player.marks);
    this.#face.show(this.player.view);
  }

  #end() {
    if (!this.player) return;
    this.#session?.remove(this.player);
    this.player.stop();
    this.player = null;
  }

  stop() {
    this.#end();
    this.#beside.end();
    this.#zoom.stop();
    this.#face.stop();
    this.el.remove();
  }
}

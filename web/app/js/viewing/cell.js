// One cell with a camera: the picture with its tools, and the player behind it.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { sign } from '../../../js/ui.js';
import { ArchivePlayer } from './archive-player.js';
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
  el;

  /** `enlarge()` and `remove()` run when the reader presses the tools of the cell. */
  constructor({ camera, connections, enlarge, remove }) {
    this.camera = camera;
    this.#connections = connections;
    this.#face = new Face(camera.name, (width) => this.player?.resize?.(width));
    this.#enlarge = iconButton('enlarge', t('view.enlarge'), enlarge, { kind: 'vw-tool' });
    this.el = h('div', { class: 'vw-cell', tabindex: 0, role: 'group', 'aria-label': camera.name }, this.#face.el,
      h('div', { class: 'vw-tools' }, this.#enlarge, iconButton('close', t('view.remove'), remove, { kind: 'vw-tool' })));
    this.#zoom = new Zoom({ box: this.el, canvas: this.#face.canvas, changed: (scale) => this.#zoomed(scale) });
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
      const given = { camera, connection: this.#connections.of(camera.server), face: this.#face, changed: () => this.paint() };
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

  /** Draws how things are. Also runs now and then, for what is counted down. */
  paint() {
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
    this.#zoom.stop();
    this.#face.stop();
    this.el.remove();
  }
}

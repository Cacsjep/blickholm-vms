// One cell with a camera: the picture with its tools, and the player behind it.
import { h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { ArchivePlayer } from './archive-player.js';
import { Face, problemState } from './face.js';
import { LivePlayer } from './live.js';
import { MotionCells } from './motion-cells.js';
import { BesideTools, iconButton, paintTool, renameButton } from './tools.js';
import { Zoom } from './zoom.js';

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
  #tools;
  #motion;
  /** What moves is marked in the picture. */
  #isMarked = false;
  #cells = new MotionCells();
  el;

  /** `enlarge()` and `remove()` run when the reader presses the tools of the cell, `sounds()` before its sound is switched on. */
  constructor({ camera, connections, enlarge, remove, sounds }) {
    this.camera = camera;
    this.#connections = connections;
    this.#face = new Face(camera.name, (width) => this.player?.resize?.(width));
    this.#enlarge = iconButton('enlarge', t('view.enlarge'), enlarge, { kind: 'vw-tool' });
    this.#tools = new BesideTools({ face: this.#face, sounds });
    this.#face.over.append(this.#cells.el);
    this.#motion = iconButton('changes', t('view.changes.show'), () => {
      this.#isMarked = !this.#isMarked;
      this.player?.watch?.(this.#isMarked);
      this.paint();
    }, { kind: 'vw-tool', hidden: true });
    this.el = h('div', { class: 'vw-cell', tabindex: 0, role: 'group', 'aria-label': camera.name }, this.#face.el,
      h('div', { class: 'vw-tools' }, this.#tools.buttons, this.#motion, this.#enlarge, iconButton('close', t('view.remove'), remove, { kind: 'vw-tool' })));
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
      const given = { camera, connection: this.#connections.of(camera.server), face: this.#face, changed: () => this.paint(), beside: this.#tools.beside };
      this.player = session ? new ArchivePlayer({ ...given, clock: session.clock }) : new LivePlayer(given);
      if (!session) {
        this.player.motion = ({ cells }) => this.#moved(cells);
        this.player.watch(this.#isMarked);
      }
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
  mute() { this.#tools.beside.set('sound', false); }

  /** `cells`: where the recording server saw a change, or null. */
  #moved(cells) {
    // One that was on its way when it was switched off.
    if (!this.#isMarked) return;
    this.#mark(!!cells);
    if (cells) this.#cells.draw(cells, this.#face.canvas);
  }

  /** Without cells of the server, as with a recording, the browser itself looks where the picture changes. */
  #mark(hasCells) {
    const { changes } = this.#face;
    if (!this.#isMarked || !hasCells) this.#cells.clear();
    const isOwn = this.#isMarked && !hasCells;
    if (changes.isOn !== isOwn) changes.set(isOwn);
  }

  /** Draws how things are. Also runs now and then, for what is counted down. */
  paint() {
    this.#tools.paint();
    this.#mark(this.player?.hasCells === true);
    paintTool(this.#motion, { isThere: this.#face.hasPicture, isOn: this.#isMarked, isBad: false, text: t(this.#isMarked ? 'view.changes.hide' : 'view.changes.show') }, 'changes');
    if (!this.player) {
      const gone = this.#isListCut ? 'view.not_listed' : 'view.gone';
      this.#face.show(problemState({ code: this.#isGone ? gone : 'view.no_server' }));
      return;
    }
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
    this.#tools.beside.end();
    this.#zoom.stop();
    this.#face.stop();
    this.el.remove();
  }
}

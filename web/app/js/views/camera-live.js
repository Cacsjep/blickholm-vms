// The small live picture in the view of a camera, by the modules of the viewing area, and what comes with it: how much
// moves in front of the camera at this moment. Sound and objects are switched as in the viewing area.
import { h } from '../../../js/dom.js';
import { Connection } from '../viewing/connection.js';
import { Face } from '../viewing/face.js';
import { LivePlayer } from '../viewing/live.js';
import { MotionCells } from '../viewing/motion-cells.js';
import { BesideTools } from '../viewing/tools.js';

/** What is counted down in the picture is drawn this often. */
const PAINT_EVERY = 1000;

/** The live picture, whose messages about the state and about what moves are also told to somebody else. */
class ToldPlayer extends LivePlayer {
  /** Is set after the first messages could have come: the connection answers later than this turn. */
  told = () => {};
  moves = () => {};

  state(message) {
    super.state(message);
    this.told(message);
  }

  motion(message) {
    this.moves(message);
  }

  down(how) {
    super.down(how);
    this.told?.(null);
  }
}

/**
 * How much moves, in a `state` message of the media connection: `value` from 0 to 100, whether that is motion, by what
 * it is found (`by`: "pictures", "frame_sizes" or null), and the `reason` why it is not by the pictures.
 */
function motionOf(message) {
  const { value, on, detected_by: by = null, detected_why: reason = null } = message?.motion ?? {};
  return Number.isFinite(value) ? { activity: value, isMotion: on === true, by, reason } : { activity: null, isMotion: null };
}

/** `moved({ activity, isMotion, by, reason })` runs with every message; the first two are null while nothing is known. */
export function cameraLive({ camera, moved }) {
  const connection = new Connection(camera.server);
  const face = new Face(camera.name, (width) => player?.resize(width));
  const tools = new BesideTools({ face });
  let player = null;
  const cells = new MotionCells();
  face.over.append(cells.el);
  /** What moves is marked in the picture: by the cells of the recording server, or by the browser's own look while it has none. */
  let isMarked = false;
  let hasCells = false;
  const paintMarks = () => {
    if (!isMarked || !hasCells) cells.clear();
    const isOwn = isMarked && !hasCells;
    if (face.changes.isOn !== isOwn) face.changes.set(isOwn);
  };
  let timer = null;
  const paint = () => {
    if (!player) return;
    tools.paint();
    face.show(player.view);
  };
  /** Its place in the page is open. */
  let isOpen = true;
  const hide = () => {
    const isAway = document.hidden || !isOpen;
    if (isAway) cells.clear();
    player?.pause(isAway);
  };
  return {
    changes: face.changes,
    el: h('div', { class: 'camera-live' }, face.el, h('div', { class: 'vw-tools' }, tools.buttons)),
    /** The picture has to be in the page, so that its size is known. */
    start() {
      player = new ToldPlayer({ camera, connection, face, changed: paint, beside: tools.beside });
      player.told = (message) => {
        const now = motionOf(message);
        hasCells = now.by === 'pictures';
        paintMarks();
        moved(now);
      };
      player.moves = ({ on, value, cells: seen }) => {
        // One that was on its way when it was switched off.
        if (!isMarked) return;
        hasCells = !!seen;
        paintMarks();
        if (hasCells) cells.draw(seen, face.canvas);
        moved({ activity: value, isMotion: on });
      };
      player.watch(isMarked);
      timer = setInterval(paint, PAINT_EVERY);
      document.addEventListener('visibilitychange', hide);
      paint();
    },
    /** Whether what moves is marked in the picture, and told at once. */
    mark(on) {
      isMarked = on;
      player?.watch(on);
      paintMarks();
    },
    /** Whether the picture is in sight: a stream nobody sees is not asked for. */
    show(on) {
      isOpen = on;
      hide();
    },
    stop() {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', hide);
      player?.stop();
      tools.beside.end();
      face.stop();
      connection.stop();
    },
  };
}

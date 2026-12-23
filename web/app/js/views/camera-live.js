// The small live picture in the view of a camera, by the modules of the viewing area, and what comes with it: how much
// moves in front of the camera at this moment. Sound and objects are switched as in the viewing area.
import { h } from '../../../js/dom.js';
import { Connection } from '../viewing/connection.js';
import { Face } from '../viewing/face.js';
import { LivePlayer } from '../viewing/live.js';
import { BesideTools } from '../viewing/tools.js';

/** What is counted down in the picture is drawn this often. */
const PAINT_EVERY = 1000;

/** The live picture, whose messages about the state are also told to somebody else. */
class ToldPlayer extends LivePlayer {
  /** Is set after the first messages could have come: the connection answers later than this turn. */
  told = () => {};

  state(message) {
    super.state(message);
    this.told(message);
  }

  down(how) {
    super.down(how);
    this.told?.(null);
  }
}

/** How much moves, in a `state` message of the media connection: `value` from 0 to 100, and whether that is motion. */
const motionOf = (message) => (Number.isFinite(message?.motion?.value) ? { activity: message.motion.value, isMotion: message.motion.on === true } : { activity: null, isMotion: null });

/** `moved({ activity, isMotion })` runs with every message; both are null while nothing is known. */
export function cameraLive({ camera, moved }) {
  const connection = new Connection(camera.server);
  const face = new Face(camera.name, (width) => player?.resize(width));
  const tools = new BesideTools({ face });
  let player = null;
  let timer = null;
  const paint = () => {
    if (!player) return;
    tools.paint();
    face.marks(player.marks);
    face.show(player.view);
  };
  /** Its place in the page is open. */
  let isOpen = true;
  const hide = () => player?.pause(document.hidden || !isOpen);
  return {
    el: h('div', { class: 'camera-live' }, face.el, h('div', { class: 'vw-tools' }, tools.buttons)),
    /** The picture has to be in the page, so that its size is known. */
    start() {
      player = new ToldPlayer({ camera, connection, face, changed: paint, beside: tools.beside });
      player.told = (message) => moved(motionOf(message));
      timer = setInterval(paint, PAINT_EVERY);
      document.addEventListener('visibilitychange', hide);
      paint();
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

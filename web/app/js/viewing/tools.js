// The small buttons over a picture, and those for the sound and the objects of a camera, which a cell of the viewing
// area and the page of a camera share.
import { fill, h } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { sign } from '../../../js/ui.js';
import { Beside } from './beside.js';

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
export function paintTool(button, { isThere, isOn, isBad, text }, icon) {
  const next = JSON.stringify([isThere, isOn, isBad, text]);
  if (button.dataset.state === next) return;
  button.dataset.state = next;
  button.hidden = !isThere;
  button.classList.toggle('on', isOn);
  button.classList.toggle('bad', isBad);
  button.setAttribute('aria-pressed', String(isOn));
  renameButton(button, icon, text);
}

/** `beside` is for the player. `paint()` has to run now and then too, because silence is only noticed after a while. */
export class BesideTools {
  beside;
  #sound;
  #objects;

  /** `sounds()` runs before the sound is switched on. */
  constructor({ face, sounds = () => {} }) {
    this.beside = new Beside({ face, changed: () => this.paint() });
    this.#sound = iconButton('soundoff', t('view.sound.on'), () => {
      const on = !this.beside.sound.isOn;
      if (on) sounds();
      this.beside.set('sound', on);
    }, { kind: 'vw-tool', hidden: true });
    this.#objects = iconButton('objects', t('view.objects.show'), () => this.beside.set('metadata', !this.beside.objects.isOn), { kind: 'vw-tool', hidden: true });
  }

  get buttons() { return [this.#sound, this.#objects]; }

  paint() {
    const { sound, objects } = this.beside;
    paintTool(this.#sound, sound, sound.isOn ? 'sound' : 'soundoff');
    paintTool(this.#objects, objects, 'objects');
  }
}

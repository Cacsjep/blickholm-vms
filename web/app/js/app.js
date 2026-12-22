// Which of the three surfaces is shown: the first set-up, the sign-in or the shell. The address
// is left alone when the session ends, so signing in again leads back to where the user was.
import { fill, h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { nameKitButtons } from '../../js/kit-texts.js';
import { ask, isSignedOut, onSignedOut } from './ask.js';
import { Decisions } from './decisions.js';
import { loading, standStill, unsay } from '../../js/ui.js';
import { wizard } from './setup/wizard.js';
import { Shell } from './shell.js';
import { signIn } from './signin.js';
import { Store } from './store.js';

export class App {
  user = null;
  store = null;
  decisions = null;
  #place;
  #surface = null;
  #show = null;
  #start;

  /** `start`: what a scene of the gallery begins with: `{ wizard, signIn, search, side }`. */
  constructor(place, start = {}) {
    this.#place = place;
    this.#start = start;
    onSignedOut(() => this.#ended());
  }

  /** Asks who is signed in, and without anybody what comes first. */
  async open() {
    this.#wait();
    try {
      const { user } = await ask('GET', '/api/session', undefined, { quiet: true });
      return this.enter(user);
    } catch (problem) {
      if (!isSignedOut(problem)) return this.toSignIn({ unready: problem });
    }
    return this.#comeIn(this.#start.signIn);
  }

  /** Somebody is signed in. */
  enter(user) {
    this.user = user;
    this.store = new Store();
    this.decisions = new Decisions(this.store);
    this.#set(() => new Shell(this, { search: this.#start.search, side: this.#start.side }));
    this.store.start();
  }

  /** `given`: what the sign-in shows at once, see `signIn`. */
  toSignIn(given = {}) {
    this.#leave();
    this.#set(() => signIn(this, given));
  }

  async signOut() {
    try {
      await ask('DELETE', '/api/session', undefined, { quiet: true });
    } catch (problem) {
      // Without the answer the session may go on, so the page must not look as if it had ended.
      if (!isSignedOut(problem)) throw problem;
    }
    history.replaceState(null, '', location.pathname + location.search);
    this.toSignIn();
  }

  /** The same surface again, after the language was changed. */
  repaint() {
    this.#set(this.#show);
    standStill(this.#place);
    nameKitButtons();
  }

  /** Opens the view of a node, see the shell. */
  go(key) {
    this.#surface.go(key);
  }

  /** The first set-up, the sign-in, or the sign-in with the reason why nobody can come in now. */
  async #comeIn(given) {
    try {
      const { needed } = await ask('GET', '/api/setup');
      if (needed) this.#setup();
      else this.toSignIn(given);
    } catch (unready) {
      this.toSignIn({ ...given, unready });
    }
  }

  #setup() {
    // Kept here, so that a change of the language does not lose what was entered.
    const entered = { step: 'language', name: '', password: '', again: '', ...this.#start.wizard };
    this.#set(() => wizard(this, entered));
  }

  #ended() {
    if (!this.user) return;
    const { name } = this.user;
    for (const dialog of document.querySelectorAll('ak-dialog')) dialog.close();
    this.#leave();
    this.#wait();
    this.#comeIn({ name, note: 'signin.ended' });
  }

  /** Nothing of the user stays on the screen for whoever comes next. */
  #leave() {
    unsay();
    this.store?.stop();
    this.user = null;
    this.store = null;
    this.decisions = null;
  }

  #wait() {
    this.#set(() => ({ el: h('main', { class: 'entry' }, loading()) }));
  }

  #set(show) {
    this.#surface?.stop?.();
    this.#show = show;
    this.#surface = show();
    fill(this.#place, this.#surface.el);
    this.#surface.shown?.();
    if (!this.user) document.title = t('product.name');
  }
}

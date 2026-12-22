// The frame of the window: mark, name and state in the notches, the view, language and theme.
import { call } from '../../js/api.js';
import { fill, h, setText } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { nameKitButtons } from '../../js/kit-texts.js';
import { languageSwitch, themeSwitch } from '../../js/switches.js';
import { overall } from '../../js/health.js';
import { askRestart } from './restart.js';
import { badge, comeIn, say, standStill } from '../../js/ui.js';
import { openView } from './view.js';

const place = (id) => document.getElementById(id);

export class App {
  #view = null;
  #first;
  #badge = '';
  #kind;
  #version = h('span', { class: 'version' });

  /** `first`: the strip that is open at the start. */
  constructor(store, context, first) {
    this.store = store;
    this.context = context;
    this.#first = first;
  }

  /** "management", "recording", or undefined while neither the service nor the tray program said it. */
  get kind() { return this.store.state.status?.info.kind ?? this.context.service; }
  get mayChange() { return this.context.administrator !== false; }

  start() {
    this.store.addEventListener('change', () => {
      if (this.kind !== this.#kind) return this.#paint();
      this.#paintState();
      this.#paintVersion();
      this.#view.update(this.store.state);
      return undefined;
    });
    addEventListener('hashchange', () => this.#followMenu());
    this.#paint();
    this.#followMenu();
  }

  certificateChanged() {
    this.#view.renew();
    this.store.refresh();
  }

  /** The menu of the tray icon opens the window with `#restart`: the question comes at once. */
  #followMenu() {
    if (location.hash !== '#restart') return;
    history.replaceState(null, '', location.pathname + location.search);
    if (this.mayChange) askRestart(this);
  }

  #paint() {
    const again = !!this.#view;
    this.#kind = this.kind;
    fill(place('name'), h('span', { class: 'pill small lead' }, h('span', { class: 'mark', 'aria-hidden': 'true' }), t('product.name')));
    this.#paintFoot();
    this.#badge = '';
    this.#paintState();
    this.#view = openView(this, this.#first);
    fill(place('page'), comeIn(h('div', {}, this.#view.el)));
    this.#view.update(this.store.state);
    if (again) standStill(place('page'));
  }

  #paintState() {
    const now = overall(this.store);
    if (this.#badge === now.text) return;
    this.#badge = now.text;
    fill(place('state'), badge(now));
    document.title = t('product.window', { state: now.text });
  }

  #paintFoot() {
    fill(place('foot'), languageSwitch((name) => this.#speak(name)), this.#version, themeSwitch());
    this.#paintVersion();
  }

  #paintVersion() {
    const version = this.store.state.status?.info.version;
    const text = version ? t('foot.version', { version }) : '';
    // Two versions beside each other are a half finished update, so both are named.
    const other = version && this.context.version && this.context.version !== version;
    setText(this.#version, other ? `${text}, ${t('about.tray', { version: this.context.version })}` : text);
  }

  /** Here at once, and in the menu of the tray icon too. */
  async #speak(name) {
    this.#paint();
    nameKitButtons();
    try {
      await call('POST', '/tray/language', { lang: name });
    } catch (problem) {
      say(errorText(problem), 'warn');
    }
  }
}

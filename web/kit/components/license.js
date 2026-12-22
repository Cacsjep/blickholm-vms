// <ak-license>: whether the app may run on this device, by the license key of its vendor. Shows
// the state, a demo's days left, the device's serial number (the key is made for it) and the
// vendor's page; an administrator pastes a key here or removes it. The key is checked by the app
// (acapkit-license), never by the page.
import { Light, define, esc, fire } from '../core/dom.js';
import { getAllowed, send } from '../core/http.js';
import { icon } from '../core/icons.js';

/** The pill per state: its word and its tone. */
const BADGE = {
  licensed: ['Licensed', 'on'],
  demo: ['Demo', 'warn'],
  missing: ['No license', 'bad'],
  expired: ['Ended', 'bad'],
  'other-device': ['Other device', 'bad'],
  'other-app': ['Other app', 'bad'],
  invalid: ['Not valid', 'bad'],
  'no-serial': ['Cannot check', 'warn'],
  off: ['Licensing off', 'warn'],
};

export class License extends Light {
  static observedAttributes = ['src', 'readonly'];
  #token = 0;
  #lowered = false;
  #doc = null;

  make() {
    // The key field's own "change" stays inside: this element reports its own, once the app kept a key.
    this.addEventListener('change', (e) => { if (e.target !== this) e.stopPropagation(); }, true);
    this.addEventListener('click', (e) => {
      const b = e.target.closest('button[data-do]');
      if (!b || !this.contains(b)) return;
      if (b.dataset.do === 'again') this.reload();
      else if (b.dataset.do === 'copy') this.#copy(b);
      else if (b.dataset.do === 'enter') this.#enter();
      else if (b.dataset.do === 'remove') this.#remove();
    });
    // Enter in the field enters the key; Shift+Enter is a new line, which the key does not need.
    this.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && e.target.closest?.('[data-key]')) {
        e.preventDefault();
        this.#enter();
      }
    });
    this.reload();
  }

  update() { this.reload(); }

  /** The license as the app said it last: `{ state, allowed, sentence, kind, until, daysLeft, issued, serial, app, page, entered }`. */
  get license() { return this.#doc ? { ...this.#doc } : null; }

  #src() { return this.getAttribute('src') || 'api/admin/license'; }
  #off() { return this.hasAttribute('readonly') || this.#lowered; }

  /** Asks the app again. */
  async reload() {
    const mine = ++this.#token;
    this.setAttribute('aria-busy', 'true');
    if (!this.children.length) this.innerHTML = '<div class="group"><div class="row"><span class="grow sec">Reading</span><ak-spinner></ak-spinner></div></div>';
    try {
      const { doc, lowered } = await getAllowed(this.#src());
      if (mine !== this.#token) return;
      this.#lowered = lowered;
      this.#doc = doc || {};
      this.#paint();
      fire(this, 'loaded', this.license);
    } catch (err) {
      if (mine !== this.#token) return;
      const denied = err.status === 401 || err.status === 403;
      this.innerHTML = `<div class="group"><div class="row" role="alert"><span class="grow">${esc(denied ? 'Your user may not see the license' : err.message)}<span class="sub">${denied ? 'Ask an administrator' : 'The app did not say how its license stands'}</span></span>${denied ? '' : '<button class="pill small" type="button" data-do="again">Try again</button>'}</div></div>`;
      fire(this, 'error', err.message);
    } finally {
      if (mine === this.#token) this.removeAttribute('aria-busy');
    }
  }

  #paint(said = '', bad = false) {
    const d = this.#doc;
    const [word, tone] = BADGE[d.state] || ['Unknown', 'warn'];
    // The days left stand in the sentence; the pill stays one short word that always fits.
    const pill = d.state === 'demo' && d.daysLeft === 1 ? 'Last day' : word;
    const rows = [`<div class="row" data-part="state"><span class="grow">License<span class="sub">${esc(d.sentence || '')}</span></span><span class="badge ${tone}">${esc(pill)}</span></div>`];
    rows.push(`<div class="row" data-part="serial"><span class="grow">Serial number<span class="sub">A license key is made for this number</span></span>${d.serial
      ? `<span class="val">${esc(d.serial)}</span><button class="pill small icon" type="button" data-do="copy" aria-label="Copy the serial number" data-tip="Copy">${icon('copy')}</button>`
      : '<span class="val sec">Not known</span>'}</div>`);
    if (d.until && (d.state === 'licensed' || d.state === 'demo' || d.state === 'expired')) rows.push(`<div class="row"><span class="grow">${d.state === 'expired' ? 'Ended after' : 'Valid until'}</span><span class="val">${esc(d.until)}</span></div>`);
    if (d.issued && d.allowed) rows.push(`<div class="row"><span class="grow">Issued</span><span class="val">${esc(d.issued)}</span></div>`);
    // The vendor's page is offered as long as there is something to get there: a key, or one after the demo.
    if (d.page && d.state !== 'licensed' && d.state !== 'off') rows.push(`<div class="row" data-part="page"><span class="grow">${d.state === 'demo' ? 'Buy a license' : 'Get a license key'}<span class="sub">${d.state === 'demo' ? 'On the vendor\'s page, for this serial number' : 'Or a demo key, on the vendor\'s page for this serial number'}</span></span><a class="pill small" href="${esc(d.page)}" target="_blank" rel="noopener noreferrer">Open</a></div>`);
    let form = '';
    if (d.state === 'off') {
      // A development build: there is nothing to enter, and the page says plainly that this is not a licensed app.
    } else if (this.#off()) {
      if (!d.allowed) form = '<div class="group"><div class="row"><span class="grow sec">Only an administrator can enter a license key</span></div></div>';
    } else if (d.serial || d.entered) {
      form = `<div class="group"><div class="row ak-ptall" data-key><span class="grow">${d.allowed ? 'Another license key' : 'License key'}<span class="sub"${bad ? ' role="alert"' : ''} data-said>${esc(said || 'Paste the key as it came. It starts with AK1.')}</span></span><ak-field label="License key" rows="3" maxlength="2048" placeholder="AK1..."></ak-field></div>`
        + `<div class="row"><span class="grow"></span>${d.entered ? '<button class="pill small" type="button" data-do="remove" data-confirm="Remove the key?">Remove key</button>' : ''}<button class="pill small primary" type="button" data-do="enter">Enter key</button></div></div>`;
    }
    this.innerHTML = `<div class="group">${rows.join('')}</div>${form}`;
    this.dataset.state = d.state || '';
    this.querySelector('[data-key]')?.toggleAttribute('data-refused', bad);
  }

  async #copy(b) {
    try {
      await navigator.clipboard.writeText(this.#doc.serial);
      b.setAttribute('data-tip', 'Copied');
      b.innerHTML = icon('check');
      setTimeout(() => { b.setAttribute('data-tip', 'Copy'); b.innerHTML = icon('copy'); }, 1500);
    } catch {
      // Without the clipboard (a page over plain HTTP) the number is selected for copying by hand.
      const val = b.previousElementSibling;
      getSelection().selectAllChildren(val);
    }
  }

  async #enter() {
    const field = this.querySelector('[data-key] ak-field');
    const key = String(field?.value || '').replace(/\s/g, '');
    const said = this.querySelector('[data-said]');
    const button = this.querySelector('button[data-do="enter"]');
    if (!key) { said.textContent = 'Paste a license key first'; said.setAttribute('role', 'alert'); field.focus?.(); return; }
    button.disabled = true;
    button.innerHTML = '<ak-spinner label="Checking"></ak-spinner>';
    try {
      this.#doc = await send('PUT', this.#src(), { key });
      this.#paint();
      fire(this, 'change', this.license);
    } catch (err) {
      // The app says why it refused; the key stays in the field to be corrected.
      this.#paint(err.message, true);
      const again = this.querySelector('[data-key] ak-field');
      if (again) again.value = key;
      fire(this, 'error', err.message);
    }
  }

  async #remove() {
    try {
      this.#doc = await send('DELETE', this.#src());
      this.#paint();
      fire(this, 'change', this.license);
    } catch (err) {
      this.#paint(err.message, true);
      fire(this, 'error', err.message);
    }
  }

  static describe = {
    tag: 'ak-license',
    purpose: 'Whether the app may run on this device by its vendor\'s license key: licensed, a demo with its days left, or why not. Shows the serial number the key is made for, with a button to copy it, and a link to the vendor\'s page for a key or a demo key. An administrator pastes a key or removes it. The app checks the key itself (acapkit-license), offline; the page never decides.',
    level: 'admin',
    crate: 'acapkit-license',
    routes: [
      { method: 'GET', path: 'api/admin/license', answer: '{ "state": "licensed" | "demo" | "missing" | "expired" | "other-device" | "other-app" | "invalid" | "no-serial" | "off" (a development build without licensing), "allowed": boolean, "sentence": string, "kind": "paid" | "demo" | null, "until": "YYYY-MM-DD" | null, "daysLeft": number | null (today counted: 1 on the last day), "issued": "YYYY-MM-DD" | null, "serial": string | null, "app": string, "page": string | null (the vendor\'s page with this serial filled in), "entered": boolean }. Added by acapkit_license::routes, also at api/view/license.' },
      { method: 'PUT', path: 'api/admin/license', answer: 'Body: { "key": "AK1..." }. Answers like GET. 422 with { "error": sentence } when the key does not let the app run on this device; the kept key stays then.' },
      { method: 'DELETE', path: 'api/admin/license', answer: 'Forgets the entered key. Answers like GET.' },
    ],
    attributes: [
      { name: 'src', type: 'string', default: 'api/admin/license', description: 'Where the license is read and a key entered. From a page in ui/ it is "../api/admin/license". A user who may not read it there gets "../api/view/license" and sees the state without the form.' },
      { name: 'readonly', type: 'boolean', description: 'Shows the state and lets no key be entered.' },
    ],
    properties: [{ name: 'license', type: 'object | null', readonly: true, description: 'The license as the app said it last, as in the answer of GET.' }],
    methods: [{ name: 'reload()', returns: 'Promise<void>', description: 'Asks the app again, for example after the page was open for a day and a demo may have ended.' }],
    events: [
      { name: 'loaded', detail: 'license', description: 'The app said how its license stands.' },
      { name: 'change', detail: 'license', description: 'A key was entered or removed, and the app kept it. Check `allowed` to switch the page\'s parts on or off.' },
      { name: 'error', detail: 'string', description: 'Reading failed, or a key was refused. The detail is a sentence for the user; the component shows it too.' },
    ],
    slots: [],
    parts: [],
    states: ['reading', 'licensed', 'demo with days left', 'demo on its last day', 'no license', 'demo ended', 'key for another device', 'key not valid', 'serial number not known', 'licensing off in a development build', 'a key refused', 'read only', 'not allowed', 'reading failed'],
    keyboard: 'Tab reaches the copy button, the link, the field and the buttons. Enter in the field enters the key. Remove asks by a second press.',
    example: '<ak-license src="../api/admin/license"></ak-license>',
  };
}

define('ak-license', License);

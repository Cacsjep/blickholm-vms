// The page as a person uses it: looking, clicking, typing. Every wait has a time limit.
import { writeFile } from 'node:fs/promises';
import { inPage } from './in-page.mjs';
import { Failure, until } from './wait.mjs';

const LIMIT = 15_000;
const MOST_ERRORS = 50;
const ASKED_FOR_CERTIFICATE = 'The server asks for a client certificate, and Chrome may be waiting for somebody to choose one. Use chrome-headless-shell (npx @puppeteer/browsers install chrome-headless-shell@stable, then BH_E2E_CHROME), or an account without certificates of its own.';

export class Page {
  /** What the page wrote as an error, and what it failed to load. */
  errors = [];
  /** How many documents have loaded to their end. */
  #loads = 0;
  #browser;
  #session;

  static async open(browser) {
    const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
    const page = new Page(browser, sessionId);
    await Promise.all(['Page.enable', 'Runtime.enable', 'Log.enable'].map((method) => page.#send(method)));
    await page.#send('Security.setIgnoreCertificateErrors', { ignore: true });
    await page.#send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await page.#send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.#send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    await page.#send('Page.addScriptToEvaluateOnNewDocument', { source: `(${inPage})()` });
    return page;
  }

  constructor(browser, session) {
    this.#browser = browser;
    this.#session = session;
    browser.listen((method, params, sessionId) => {
      if (sessionId === session) this.#hear(method, params);
    });
  }

  /** Waits for the load event: the answer of the command itself may stay away. */
  async go(address) {
    const before = this.#loads;
    let answer = null;
    this.#send('Page.navigate', { url: address }).then((said) => { answer = said; }, (problem) => { answer = { errorText: problem.message }; });
    try {
      await until(`${address} to load`, LIMIT, () => {
        if (answer?.errorText) throw new Failure(`${address} to load`, answer.errorText);
        if (this.#loads === before) throw new Error(answer ? 'it was opened, but did not load to its end' : 'Chrome has not even opened the connection to the end');
      });
    } catch (problem) {
      if (!answer && problem instanceof Failure) problem.advice = ASKED_FOR_CERTIFICATE;
      throw problem;
    }
  }

  /** Waits until `condition(...args)`, which runs in the page, is true. */
  until(expected, condition, ...args) {
    return until(expected, LIMIT, async () => {
      if (!await this.#run(condition, ...args)) throw new Error(await this.#run(() => `${location.href} shows: ${bhE2e.seen()}`));
    });
  }

  sees(target) {
    return until('an element to be seen', LIMIT, () => this.#run((it) => { bhE2e.one(it); }, target));
  }

  /** `within`: a target; without it the text may stand anywhere. */
  seesText(text, within) {
    return until(`the text "${text}"`, LIMIT, async () => {
      const found = await this.#run((wanted, place) => (bhE2e.hasText(wanted, place) ? null : bhE2e.seen(place)), text, within ?? null);
      if (found !== null) throw new Error(`the text "${found}"`);
    });
  }

  async click(target) {
    const at = await until('an element that can be clicked', LIMIT, () => this.#run((it) => bhE2e.place(it), target));
    const press = (type, buttons) => this.#send('Input.dispatchMouseEvent', { type, ...at, buttons, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: type === 'mouseMoved' ? 0 : 1 });
    await press('mouseMoved', 0);
    await press('mousePressed', 1);
    await press('mouseReleased', 0);
  }

  /** Puts `text` in the place of what the field holds. An error never repeats it. */
  async type(target, text) {
    await this.click(target);
    await this.#run((it) => { bhE2e.one(it).select(); }, target);
    await this.#send('Input.insertText', { text });
    const isThere = await this.#run((it, wanted) => bhE2e.one(it).value === wanted, target, text);
    if (!isThere) throw new Failure(`the field "${target.label}" to hold what was typed`, 'something else');
  }

  async picture(file) {
    await this.#run(() => bhE2e.still());
    await this.#shoot(file);
  }

  /** For a page in any state: it does not wait for anything. */
  async pictureOfFailure(file) {
    await this.#shoot(file);
  }

  /** Where the page is and what it shows. */
  describe() {
    return this.#run(() => `${location.href} shows: ${bhE2e.seen()}`);
  }

  async #shoot(file) {
    const { data } = await this.#send('Page.captureScreenshot', { format: 'png' });
    await writeFile(file, Buffer.from(data, 'base64'));
  }

  #send(method, params) {
    return this.#browser.send(method, params, this.#session);
  }

  /** Runs a function in the page. It goes there as text, so it sees nothing but its arguments. */
  async #run(work, ...args) {
    const { result, exceptionDetails } = await this.#send('Runtime.evaluate', {
      expression: `(${work})(...${JSON.stringify(args)})`, awaitPromise: true, returnByValue: true,
    });
    if (exceptionDetails) {
      const said = exceptionDetails.exception?.description ?? exceptionDetails.text;
      throw new Error(said.split('\n')[0].replace(/^Error: /, ''));
    }
    return result.value;
  }

  #hear(method, params) {
    if (method === 'Page.loadEventFired') this.#loads += 1;
    let text = null;
    if (method === 'Runtime.exceptionThrown') {
      const { exception, text: short } = params.exceptionDetails;
      text = exception?.description ?? short;
    } else if (method === 'Runtime.consoleAPICalled' && ['error', 'warning', 'assert'].includes(params.type)) {
      text = params.args.map((each) => each.value ?? each.description).join(' ');
    } else if (method === 'Log.entryAdded' && params.entry.level === 'error') {
      text = `${params.entry.text} ${params.entry.url ?? ''}`;
    }
    if (text !== null && this.errors.length < MOST_ERRORS) this.errors.push(text);
  }
}

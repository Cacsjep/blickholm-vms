// What a technician does in the page on the first day. The texts come from the language file, so a
// new wording does not break the test; a key that is gone does, and says so.
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { cameraStory } from './camera-story.mjs';
import { Failure } from './wait.mjs';

const NAME = 'admin';

const button = (name, within) => ({ css: 'button', name, within });

/** The steps, each `{ name, work }`; a text that `work` gives is shown in the line of the step. A picture is taken after each of them. */
export async function story({ page, system, web }) {
  const texts = JSON.parse(await readFile(path.join(web, 'lang', 'en.json'), 'utf8'));
  const t = (key) => texts[key] ?? fail(key);
  // Only here in memory: it is never printed and never written.
  const password = randomBytes(18).toString('base64url');
  const home = `https://127.0.0.1:${system.ports.management}`;

  const nameField = { label: t('signin.name') };
  const passwordField = { label: t('signin.password') };
  const wizardStep = (key) => page.seesText(t(key), { css: 'li[aria-current="step"]' });
  const servers = { css: '[role="treeitem"][data-key="recording/local"]' };
  const list = { css: '[role="list"]', name: t('servers.active') };
  const row = { css: '[role="listitem"]', within: list };

  /** The shell with the view of the system, and the tree filled from the answer of the server. */
  async function atSystem() {
    await page.seesText(t('nav.system'), { css: 'h1' });
    await page.sees(servers);
  }

  async function signIn(secret) {
    await page.type(nameField, NAME);
    await page.type(passwordField, secret);
    await page.click(button(t('signin.button')));
  }

  return [
    { name: 'open the page', async work() {
      await page.go(`${home}/`);
      await page.until('the bare address to lead to /app/', () => location.pathname === '/app/');
      await page.go(`${home}/app/?lang=en`);
      await page.seesText(t('wizard.title'));
      await wizardStep('wizard.language');
    } },
    { name: 'choose the language', async work() {
      await page.click(button(t('wizard.next')));
      await wizardStep('wizard.administrator');
    } },
    { name: 'enter the administrator', async work() {
      await page.type(nameField, NAME);
      await page.type(passwordField, password);
      await page.type({ label: t('wizard.again') }, password);
      await page.click(button(t('wizard.next')));
      await wizardStep('wizard.summary');
    } },
    { name: 'create the administrator', async work() {
      await page.click(button(t('wizard.create')));
      await atSystem();
    } },
    { name: 'sign out', async work() {
      await page.click({ css: 'button[aria-haspopup="dialog"]', name: NAME });
      await page.click(button(t('user.sign_out'), { css: '[role="dialog"]', name: t('user.menu') }));
      await page.sees(button(t('signin.button')));
    } },
    { name: 'sign in with a wrong password', async work() {
      await signIn(`${password}-wrong`);
      await page.seesText(t('error.session.wrong_login'));
    } },
    { name: 'sign in', async work() {
      await signIn(password);
      await atSystem();
    } },
    { name: 'see the waiting recording server', async work() {
      await page.click(servers);
      await page.seesText(t('servers.active'), { css: 'h1' });
      // `row` stands for exactly one: two servers in the list are a failure too.
      await page.seesText(t('server.state.pending'), row);
    } },
    { name: 'accept the recording server', async work() {
      await page.click(button(t('action.server.accept.label'), row));
      await page.seesText(t('server.state.accepted'), row);
    } },
    { name: 'the recording server knows it is accepted', work: () => system.linkIs('accepted') },
    ...cameraStory({ page, system, t, button }),
  ];
}

function fail(key) {
  throw new Failure(`the text ${key} in web/lang/en.json`, 'no such key', 'The page has changed: give the test the new key.');
}

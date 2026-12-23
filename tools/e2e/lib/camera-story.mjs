// The first camera: added in the wizard, seen live, recorded on motion, and found in the archive.
import { randomBytes } from 'node:crypto';
import { until } from './wait.mjs';

/** The rule every new system has (`bh-db`, the migration that makes the rules). */
const RULE = 'Motion everywhere';
const PATH = '/live';
const HOUR = 3_600_000;
/** Motion has to be found in the pictures, by bh-worker with FFmpeg, not guessed from the sizes of the frames. */
const needsPictures = process.env.BH_E2E_PICTURES === '1';

/** `t` and `button` are those of the story this one goes on from. */
export function cameraStory({ page, system, t, button }) {
  const login = { user: `e2e-${randomBytes(4).toString('hex')}`, password: randomBytes(18).toString('base64url') };
  const dialog = { css: 'dialog[open]' };
  const inDialog = (key) => button(t(key), dialog);
  const field = (key) => ({ label: t(`action.device.set.${key}.label`), within: dialog });
  const atStep = (key) => page.seesText(t(key), { css: 'li[aria-current="step"]', within: dialog });
  const node = (key) => ({ css: `[role="treeitem"][data-key^="${key}"]` });
  /** Known once the camera stands in the tree. */
  const camera = { id: '', name: '' };
  const cell = () => ({ css: '[role="group"]', name: camera.name });

  /** The line in the tree says in its tooltip that the thing is in order. */
  const inOrder = (what, target) => until(`${what} to be in the tree with the state "${t('thing.state.applied')}"`, 40_000, async () => {
    const tip = await page.read((it) => bhE2e.one(it).dataset.tip, target);
    if (tip !== t('thing.state.applied')) throw new Error(`the state "${tip}"`);
  });

  /** What the cell of the camera shows: `shows` as in `viewing/face.js`, and its words. */
  const face = () => page.read((it) => {
    const { dataset } = bhE2e.one(it).querySelector('[data-shows]');
    return { shows: dataset.shows, isDim: 'dim' in dataset, text: bhE2e.seen(it) };
  }, cell());

  const describe = ({ shows, isDim, text }) => `the cell shows "${shows}"${isDim ? ', darkened' : ''}: ${text}`;

  /** The value an action gives for the camera. For actions that only read. */
  const ask = (name, given = {}) => page.read(async (action, id, inputs) => {
    const response = await fetch(`/api/do/${action}`, {
      method: 'POST', headers: { 'Content-Type': 'application/json', Accept: 'application/json' }, body: JSON.stringify({ targets: { ids: [id] }, with: inputs }),
    });
    const answer = await response.json();
    const result = answer.results?.[0];
    if (result?.state !== 'done') throw new Error(`${action} answered with status ${response.status}: ${result?.error?.error ?? answer.error ?? 'no result'}`);
    return result.value;
  }, name, camera.id, given);

  return [
    { name: 'start the simulated camera', work: () => system.startCamera(login) },
    { name: 'open the recording server', async work() {
      await page.click(node('server/'));
      await page.click(button(`${t('action.device.add.label')}…`));
      await atStep('adding.driver');
    } },
    { name: 'enter the camera', async work() {
      await page.click({ css: '[role="radio"]', name: t('driver.rtsp'), within: dialog });
      await page.click(inDialog('wizard.next'));
      await atStep('adding.address');
      await page.type(field('address'), '127.0.0.1');
      await page.type(field('port'), String(system.ports.camera));
      await page.type(field('path'), PATH);
      await page.click(inDialog('wizard.next'));
      await atStep('adding.login');
      await page.type(field('login'), login.user);
      await page.type(field('password'), login.password);
      await page.click(inDialog('wizard.next'));
      await atStep('adding.summary');
    } },
    { name: 'add the camera', async work() {
      await page.click(inDialog('action.device.add.label'));
      // The sentence as far as the name of the rule: the others say that it does not record.
      const wanted = [t('thing.state.applied'), `${t('does.motion').split('{rule}')[0]}${RULE}`];
      await until(`the wizard to say "${wanted.join('" and "')}"`, 60_000, async () => {
        const text = await page.read((it) => bhE2e.seen(it), dialog);
        if (!wanted.every((part) => text.includes(part))) throw new Error(`the wizard says: ${text}`);
      });
      await page.sees(inDialog('adding.finish'));
    } },
    { name: 'see the camera in the tree', async work() {
      await page.click(inDialog('adding.finish'));
      await inOrder('the device', node('device/'));
      // The cameras of a device are read when it is opened.
      await page.click({ css: '.twist', within: { css: `${node('device/').css}[aria-expanded="false"]` } });
      await inOrder('the camera', node('sensor/'));
      Object.assign(camera, await page.read((it) => {
        const row = bhE2e.one(it);
        return { id: decodeURIComponent(row.dataset.key.split('/')[1]), name: row.querySelector('.label').textContent.trim() };
      }, node('sensor/')));
    } },
    { name: 'see the camera live', async work() {
      await page.click({ css: '[role="treeitem"][data-key="viewing"]' });
      await page.seesText(t('nav.viewing'), { css: 'h1' });
      await page.click(node('sensor/'), { times: 2 });
      await until('a live picture', 30_000, async () => {
        const now = await face();
        if (now.shows !== 'pic' || now.isDim) throw new Error(describe(now));
      });
      // The simulated picture stands still for 5 s, then moves for 5 s.
      await until('the live picture to change', 15_000, async () => {
        const isOther = await page.read(async (it) => {
          const canvas = bhE2e.one(it).querySelector('canvas');
          const before = canvas.toDataURL();
          await new Promise((done) => { setTimeout(done, 300); });
          return canvas.toDataURL() !== before;
        }, cell());
        if (!isOther) throw new Error(`the same picture twice; ${describe(await face())}`);
      });
    } },
    // Pictures carry no mark for motion, so the recording server is asked.
    { name: 'see motion', work: () => until('motion in stream.state', 30_000, async () => {
      const state = await ask('stream.state');
      const { detected_by: by, detected_why: why } = state.motion ?? {};
      const decided = `decided by: ${by ?? 'not said'}${why ? ` (${why.code}: ${why.error})` : ''}`;
      if (needsPictures && by !== 'pictures') throw new Error(`${decided}, and BH_E2E_PICTURES=1 wants pictures`);
      if (!state.motion?.on) throw new Error(`${decided}; stream.state: ${JSON.stringify(state)}`);
      return decided;
    }) },
    { name: 'recorded on motion', work: () => until('a recorded span and a motion mark in archive.timeline', 60_000, async () => {
      const now = Date.now();
      const { spans = [], motion = [] } = await ask('archive.timeline', { from: now - HOUR, to: now });
      if (!spans.some(({ kind }) => kind === 'recorded') || !motion.length) throw new Error(`spans of the kinds [${spans.map(({ kind }) => kind)}] and ${motion.length} motion marks`);
    }) },
    { name: 'see the archive', async work() {
      await page.click({ css: '[role="radio"]', name: t('view.archive') });
      await page.sees({ css: '[data-mode="archive"]' });
      let hasGoneBack = false;
      await until('a recorded picture', 30_000, async () => {
        const now = await face();
        if (now.shows === 'pic') return;
        // The archive opens a few seconds before now, which may lie between two recordings.
        if (!hasGoneBack && now.text.includes(t('archive.gap'))) {
          hasGoneBack = true;
          await page.click(button(t('archive.previous')));
        }
        throw new Error(describe(now));
      });
      await until('the timeline to be drawn', 15_000, async () => {
        const found = await page.read(() => {
          const canvas = bhE2e.one({ css: '.tl-canvas' });
          const warning = document.querySelector('.tl-warning:not([hidden])')?.getAttribute('aria-label');
          const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
          return warning || (data.some((byte) => byte !== 0) ? '' : 'an empty timeline');
        });
        if (found) throw new Error(found);
      });
    } },
  ];
}

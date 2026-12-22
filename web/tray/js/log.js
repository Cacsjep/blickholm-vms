// The last lines of the log, and the folder it lies in.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { t } from '../../js/lang.js';
import { panel, pill, run, sayFailure } from '../../js/ui.js';

const LINES = 200;
const LEVEL = /^\S+ (ERROR|WARN|INFO|DEBUG)\b/;

export async function openLog() {
  try {
    await call('POST', '/tray/open-log');
  } catch (problem) {
    sayFailure(problem);
  }
}

export function folderButton() {
  const button = pill(t('log.folder'), () => run(button, t('log.folder.doing'), openLog), { icon: 'folder' });
  return button;
}

export function open() {
  const tail = panel(() => call('GET', `/local/log/tail?lines=${LINES}`), ({ lines }) => paint(lines));
  const again = pill(t('log.refresh'), () => run(again, t('page.reading'), tail.read), { icon: 'refresh' });
  return {
    el: h('div', {}, tail.el, h('div', { class: 'acts' }, folderButton(), again)),
    update(state) {
      if (tail.failed && !state.failure) tail.read();
    },
  };
}

function paint(lines) {
  if (!lines.length) return h('ak-empty', { heading: t('log.empty') });
  const box = h('pre', { class: 'log', tabindex: 0, 'aria-label': t('log.title') }, lines.map((line) => {
    const level = LEVEL.exec(line)?.[1].toLowerCase() ?? '';
    return h('span', { class: level }, `${line}\n`);
  }));
  // The newest line is the last one. It can only be scrolled to once the box is in the page.
  requestAnimationFrame(() => { box.scrollTop = box.scrollHeight; });
  return box;
}

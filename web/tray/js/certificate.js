// The certificate of the service, and putting another one in its place.
import { call } from '../../js/api.js';
import { h } from '../../js/dom.js';
import { count, date, errorText, t } from '../../js/lang.js';
import { badge, banner, fieldStrip, group, outcome, panel, pill, run, sayFailure, value } from '../../js/ui.js';
import { PERSON_LIMIT } from './program.js';

const DAY = 86_400_000;
const WARN_DAYS = 30;
const PASSWORD_CODES = ['certificate.password_needed', 'certificate.wrong_password'];

export function open(app) {
  const result = outcome();
  const view = panel(() => call('GET', '/local/certificate'), paint);
  const exchange = pill(t('certificate.exchange'), () => openExchange(app, async () => {
    await view.read();
    result.ok(t(`certificate.exchanged.${app.kind}`));
    app.certificateChanged();
  }), { disabled: !app.mayChange });
  return {
    el: h('div', {}, view.el, h('div', { class: 'acts' }, exchange), result.el),
    update(state) {
      if (view.failed && !state.failure) view.read();
    },
  };
}

function paint(certificate) {
  const fact = (name, ...end) => h('div', { class: 'row' }, h('span', { class: 'grow' }, name), end);
  const names = certificate.names.join(', ') || certificate.subject;
  return group(
    h('div', { class: 'row' }, h('span', { class: 'grow' }, h('span', { class: 'title' }, t('certificate.names')), h('span', { class: 'sub' }, names))),
    fact(t('certificate.until'), value(date(certificate.valid_until)), badge(validity(certificate))),
    fact(t('certificate.issued'), value(t(certificate.self_signed ? 'certificate.self_made' : 'certificate.by_authority'))),
  );
}

export function validity(certificate) {
  const left = Date.parse(certificate.valid_until) - Date.now();
  if (left < 0) return { text: t('certificate.expired'), tone: 'bad' };
  if (Date.parse(certificate.valid_from) > Date.now()) return { text: t('certificate.not_yet'), tone: 'bad' };
  const days = Math.floor(left / DAY);
  if (days < WARN_DAYS) return { text: count('certificate.days', days), tone: 'warn' };
  return { text: t('certificate.valid'), tone: 'on' };
}

function openExchange(app, done) {
  const result = outcome();
  const file = fieldStrip({ label: t('certificate.file'), placeholder: t('certificate.file.none'), onenter: () => use.click() });
  const password = fieldStrip({ label: t('certificate.password'), type: 'password', onenter: () => use.click() });
  password.el.hidden = true;

  const choose = pill(t('certificate.choose'), () => run(choose, t('certificate.choosing'), async () => {
    result.clear();
    try {
      const { path } = await call('POST', '/tray/choose-file', { kind: 'certificate' }, { limit: PERSON_LIMIT });
      if (!path) return;
      file.field.value = path;
      file.setError('');
      askPassword('');
    } catch (problem) {
      result.bad(problem);
    }
  }), { icon: 'folder' });

  /** Shows the field with the reason, or takes it away again for another file. */
  function askPassword(reason) {
    password.el.hidden = !reason;
    password.setError(reason);
    if (reason) password.field.focus();
    else password.field.value = '';
  }

  const use = pill(t('certificate.use'), () => run(use, t('certificate.using'), async () => {
    result.clear();
    const path = file.field.value.trim();
    if (!path) return file.setError(t('certificate.file.missing'));
    try {
      const secret = password.field.value;
      await call('POST', '/local/certificate', secret ? { path, password: secret } : { path });
      dialog.close('done');
      await done();
    } catch (problem) {
      if (PASSWORD_CODES.includes(problem.code)) askPassword(errorText(problem));
      else if (dialog.isOpen) result.bad(problem);
      else sayFailure(problem);
    }
    return undefined;
  }), { kind: 'primary' });
  use.slot = 'foot';

  const dialog = h('ak-dialog', { label: t('certificate.exchange.title') },
    banner('warn', t(`certificate.warning.${app.kind}`)),
    h('div', {}, group(file.el, password.el), h('div', { class: 'acts' }, choose)),
    result.el,
    h('button', { slot: 'foot', class: 'pill', type: 'button', 'data-close': true }, t('action.cancel')), use);
  dialog.addEventListener('close', () => setTimeout(() => dialog.remove(), 400)); // after it has faded
  document.body.append(dialog);
  dialog.open();
}

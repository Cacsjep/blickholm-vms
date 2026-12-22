// The management server a recording server belongs to: how the link is, step by step, and
// entering, replacing and forgetting it.
import { call } from '../../js/api.js';
import { fill, h } from '../../js/dom.js';
import { errorText, t } from '../../js/lang.js';
import { stepList } from './steps.js';
import { ask, fieldStrip, group, outcome, panel, pill, run } from '../../js/ui.js';

const PATH = '/local/management';
const ADDRESS_CODES = ['settings.bad_management_address', 'management.not_a_management_server', 'client.unreachable', 'client.connect_timed_out', 'client.timed_out'];
/** The service answers this only until somebody confirmed that the new one takes the old one's place. */
const CONFIRM_CODES = ['management.other_address', 'management.other_certificate'];
/** The states in which entering the address is the next thing to do. */
const NEEDS_ADDRESS = ['none', 'other_certificate'];

export function open(app) {
  let formKey = null;
  let editing = false;
  const place = h('div');
  const view = panel(() => call('GET', PATH), (link) => {
    paintForm(link);
    return h('div', {}, link.state !== 'none' && progress(link));
  });

  /** The form is open when it is what comes next, else after a press on "Change". */
  function paintForm(link) {
    const asks = editing || NEEDS_ADDRESS.includes(link.state);
    const key = `${link.address} ${asks}`;
    if (key === formKey) return; // so what is being typed stays
    formKey = key;
    const edit = (on) => {
      editing = on;
      paintForm(link);
    };
    fill(place, asks ? form(app, link, view, edit) : actions(app, link, view, edit));
  }

  return {
    el: h('div', {}, view.el, place),
    saysWhy: true,
    update(state) {
      if (!state.failure) view.read();
    },
  };
}

/** How far the link is, with what to do at the step that waits or failed. */
function progress(link) {
  const { address, why } = link;
  const steps = stepList([t('management.step.contact'), t('management.step.asked'), t('management.step.accepted')]);
  const reason = why ? errorText(why) : '';
  const more = [];
  if (link.state === 'contacting') steps.set(0, 'now', t('management.contacting', { address }));
  if (link.state === 'unreachable') {
    steps.set(0, 'bad', reason);
    more.push(h('p', { class: 'hint' }, t(link.registration?.state === 'accepted' ? 'management.retries.accepted' : 'management.retries')));
  }
  if (link.state === 'other_certificate') {
    steps.set(0, 'bad', t('management.other_certificate.meaning', { address }));
  }
  if (['pending', 'accepted', 'refused'].includes(link.state)) {
    steps.set(0, 'done');
    steps.set(1, 'done');
  }
  if (link.state === 'pending') {
    steps.set(2, 'person', t('management.waiting', { name: link.registration?.name ?? t('management.this_server') }));
  }
  if (link.state === 'refused') steps.set(2, 'bad', reason);
  if (link.state === 'accepted') steps.set(2, 'done');
  return h('div', {}, steps.el, h('div', { class: 'notes' }, more));
}

/** What can be done with a link that needs nothing. */
function actions(app, link, view, edit) {
  const disabled = !app.mayChange;
  const result = outcome();
  return h('div', {}, h('div', { class: 'acts' },
    pill(t('management.change'), () => edit(true), { disabled }), forgetButton(app, link, view, result)), result.el);
}

function form(app, link, view, edit) {
  const disabled = !app.mayChange;
  const result = outcome();
  const address = fieldStrip({ label: t('management.address'), value: link.address ?? '', placeholder: '192.0.2.10:7443', disabled, onenter: () => save.click() });

  /** Without a confirmation first: only the service knows whether there is something to replace. */
  async function send(replace) {
    const wanted = address.field.value.trim();
    try {
      await call('PUT', PATH, { address: wanted, replace });
    } catch (problem) {
      if (!replace && CONFIRM_CODES.includes(problem.code)) {
        const sure = await ask({ title: t('management.replace.ask', { address: wanted }), text: errorText(problem), ok: t('management.replace.confirm') });
        return sure ? send(true) : undefined;
      }
      if (ADDRESS_CODES.includes(problem.code)) address.setError(errorText(problem));
      else result.bad(problem);
      return undefined;
    }
    edit(false);
    await view.read();
    return app.store.refresh();
  }

  const save = pill(t('management.contact'), () => run(save, t('management.contacting.short'), () => {
    result.clear();
    address.setError('');
    return send(false);
  }), { kind: 'primary', disabled });

  return h('div', {}, group(address.el),
    h('div', { class: 'acts' }, save, !NEEDS_ADDRESS.includes(link.state) && pill(t('action.cancel'), () => edit(false)), link.address && forgetButton(app, link, view, result)), result.el);
}

function forgetButton(app, link, view, result) {
  const { address } = link;
  const button = pill(t('management.forget'), async () => {
    if (!(await ask({ title: t('management.forget.ask', { address }), text: t('management.forget.text'), ok: t('management.forget.confirm') }))) return;
    await run(button, t('management.forgetting'), async () => {
      try {
        await call('DELETE', PATH);
        await view.read();
        app.store.refresh();
      } catch (problem) {
        result.bad(problem);
      }
    });
  }, { disabled: !app.mayChange });
  return button;
}

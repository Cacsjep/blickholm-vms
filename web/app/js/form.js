// Settings as strips that are changed in place: what was changed shows a bar with "Discard" and "Save", and what
// comes from the service in the meantime does not touch it.
import { fill, h, setText } from '../../js/dom.js';
import { errorText, number, t } from '../../js/lang.js';
import { banner, pill, run } from '../../js/ui.js';

/** `list` is what a choice offers, each as `[value, text]`. */
const optionsOf = (list) => list.map(([value, label]) => ({ value: String(value), label }));

/**
 * The kinds of control: each is a function of the field and `changed(value)` that gives `{ el, set(value) }`.
 * An "amount" is a whole number that may be left empty; empty is 0 for the service and `placeholder` says what it means.
 */
const CONTROLS = {
  text: (field, changed) => typed(field, changed, field.type),
  amount({ label, placeholder, unit, disabled }, changed) {
    const el = h('ak-field', { label, placeholder, unit, disabled, maxlength: 9 });
    el.addEventListener('input', () => changed(el.value.trim() === '' ? 0 : Number(el.value.trim())));
    return { el, set: (value) => { el.value = value ? String(value) : ''; } };
  },
  switch({ label, disabled }, changed) {
    const el = h('ak-switch', { label, disabled });
    el.addEventListener('change', (e) => { e.stopPropagation(); changed(e.detail); });
    return { el, set: (value) => { el.checked = !!value; } };
  },
  select: (field, changed) => chosen('ak-select', field, changed),
  seg: (field, changed) => chosen('ak-seg', field, changed),
};

function typed({ label, placeholder, disabled }, changed, type) {
  const el = h('ak-field', { label, placeholder, type, disabled, maxlength: 1000 });
  el.addEventListener('input', () => changed(el.value));
  return { el, set: (value) => { el.value = value ?? ''; } };
}

function chosen(tag, { label, options, disabled }, changed) {
  const el = h(tag, { label, disabled });
  el.addEventListener('change', (e) => { e.stopPropagation(); changed(e.detail); });
  return {
    el,
    set(value) {
      // What is set already is offered too, when it is none of the usual ones.
      const all = options.some(([one]) => String(one) === String(value)) ? options : [...options, [value, String(value)]];
      el.options = optionsOf(all);
      el.value = String(value);
    },
  };
}

/** What the usual value of a field is called. */
function usualText({ kind, options, usual, placeholder }) {
  if (kind === 'switch') return t(usual ? 'form.on' : 'form.off');
  return options?.find(([one]) => one === usual)?.[1] ?? placeholder ?? String(usual);
}

/** The button of a strip that is not at its usual value. */
export function setBack(label, usual, onclick) {
  const text = t('form.back', { usual });
  return h('button', { class: 'pill tiny icon back', type: 'button', hidden: true, 'aria-label': `${label}: ${text}`, 'data-tip': text, onclick }, h('ak-icon', { name: 'refresh' }));
}

/** What is wrong with a value before it is sent, or an empty text. */
function wrong({ kind, least = 0, most, needed }, value) {
  if (kind === 'amount' && value !== 0 && !(Number.isInteger(value) && value >= least && value <= most)) return t('form.amount', { least: number(least), most: number(most) });
  if (kind === 'amount' && needed && value === 0) return t('form.amount', { least: number(least), most: number(most) });
  return needed && kind !== 'amount' && String(value ?? '').trim() === '' ? t('form.needed') : '';
}

/**
 * `fields`: `{ key, label, kind, sub, needed, only(values), ... }`, see CONTROLS; `make(changed)` in place of `kind` for
 * a control of its own, which may be `wide`: then it stands below its strip. `save(changes, values)` resolves to an
 * error, to null when the user did not go on after a question, or to nothing when it is done. `places`: by the code
 * of an error the field it belongs to. `isNew`: everything counts as changed. Without a bar the buttons are elsewhere
 * and call `send`. `arrange(strips)`: how the strips of the fields stand, in one group without it. A field with a
 * `usual` value is marked while it has another one, and can be set back; those that are `rare` are folded away.
 */
export function editor(fields, { save, places = {}, isNew = false, hasBar = !isNew, kind = '', arrange = (all) => h('div', { class: 'group' }, all) }) {
  let now = {};
  const changes = new Map();
  const said = h('div', { class: 'notes', 'aria-live': 'polite' });
  const discard = pill(t('form.discard'), () => { changes.clear(); say(null); paint(); });
  const keep = pill(t('action.save'), () => run(keep, t('form.saving'), send), { kind });
  const bar = h('div', { class: 'acts', hidden: true }, discard, keep);
  const strips = fields.map(strip);
  const [rare, common] = [true, false].map((isRare) => strips.filter(({ field }) => !!field.rare === isRare));
  const figure = h('span', { class: 'more-says' });
  const more = rare.length > 0 && h('details', { class: 'more' }, h('summary', { class: 'pill' }, t('form.more'), figure), h('div', { class: 'group' }, rare.map(({ el }) => el)));
  const values = () => ({ ...now, ...Object.fromEntries(changes) });

  function strip(field) {
    const changed = (value) => {
      if (value === now[field.key] && !isNew) changes.delete(field.key);
      else changes.set(field.key, value);
      setError('');
      paint(field.key);
    };
    const control = field.make?.(changed) ?? CONTROLS[field.kind](field, changed);
    const note = h('p', { class: 'hint bad', role: 'alert', hidden: true });
    const text = h('span', { class: 'grow' }, field.sub ? [h('span', { class: 'title' }, field.label), h('span', { class: 'sub' }, field.sub)] : field.label);
    const back = 'usual' in field && setBack(field.label, usualText(field), () => {
      control.set(field.usual);
      changed(field.usual);
      control.el.focus?.();
    });
    const row = !field.wide && h('div', { class: 'row' }, text, back, control.el);
    const el = field.wide ? h('div', { class: 'wide-field' }, control.el, note) : h('div', {}, row, note);
    const setError = (sentence) => {
      if ('error' in control.el) control.el.error = sentence;
      setText(note, sentence);
      note.hidden = !sentence;
    };
    return { field, control, el, row, back, setError, shown: undefined };
  }

  /** `typing`: the field that the user is in; it holds what is wanted already. */
  function paint(typing) {
    const all = values();
    for (const one of strips) {
      const { key, only } = one.field;
      one.el.hidden = !!only && !only(all);
      const value = JSON.stringify(all[key]);
      if (key !== typing && value !== one.shown) one.control.set(all[key]);
      one.shown = value;
      if (!one.back) continue;
      one.back.hidden = all[key] === one.field.usual;
      one.row.classList.toggle('changed', !one.back.hidden);
    }
    const others = rare.filter(({ back }) => back && !back.hidden).length;
    setText(figure, others ? t('form.more.changed', { n: others }) : '');
    bar.hidden = !hasBar || !changes.size;
  }

  function say(problem) {
    for (const one of strips) one.setError('');
    fill(said);
    if (!problem) return;
    const place = strips.find((one) => one.field.key === places[problem.code] && !one.el.hidden);
    if (place) place.setError(errorText(problem));
    else fill(said, banner('bad', errorText(problem)));
    comeTo(place);
  }

  /** What is folded away is opened for it. */
  function comeTo(one) {
    if (rare.includes(one)) more.open = true;
    one?.control.el.focus?.();
  }

  /** Whether everything that is entered can be sent; what cannot says so. */
  function check() {
    const all = values();
    const bad = strips.filter((one) => {
      const sentence = one.el.hidden || (!isNew && !changes.has(one.field.key)) ? '' : wrong(one.field, all[one.field.key]);
      one.setError(sentence);
      return sentence;
    });
    comeTo(bad[0]);
    return !bad.length;
  }

  /** Resolves to whether it was saved. */
  async function send() {
    if (!check()) return false;
    const given = isNew ? values() : Object.fromEntries(changes);
    if (!isNew && !changes.size) return true;
    const problem = await save(given, values());
    // Null is neither a failure nor saved: the user did not go on.
    if (problem) say(problem);
    if (problem !== undefined) return false;
    changes.clear();
    now = { ...now, ...given };
    for (const { key, type } of fields) if (type === 'password') now[key] = '';
    say(null);
    paint();
    return true;
  }

  return {
    el: h('div', {}, arrange(common.map((one) => one.el)), more, said, bar),
    send, check, values, say,
    /** Its fields for a search: `[{ key, label, el }]`. */
    settings: strips.map(({ field: { key, label }, el }) => ({ key, label, el })),
    get isDirty() { return changes.size > 0; },
    /** What the service says now. */
    update(given) {
      now = { ...now, ...given };
      paint();
    },
  };
}

// The streams of a camera as a list: what each is for, what comes and how it is. One of them is opened beside the list
// with what is wanted of it.
import '../../../kit/elements/show.js';
import { h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { caption, group, value } from '../../../js/ui.js';
import { offerText, rateText, recordedOf, sizeText } from '../does.js';
import { editor } from '../form.js';
import { streamState } from '../states.js';
import { stateCause, stateMark } from './strips.js';

const CODECS = ['h264', 'h265', 'av1', 'mjpeg'];
const TRANSPORTS = ['udp', 'tcp', 'http', 'secure'];
const SIZES = [[3840, 2160], [2560, 1440], [1920, 1080], [1280, 720], [960, 540], [640, 360]];
const AUTOMATIC = 'automatic';
const label = (key) => t(`action.stream.set.${key}.label`);
const sides = (size) => (size === AUTOMATIC ? { width: 0, height: 0 } : Object.fromEntries(size.split(' × ').map((side, at) => [['width', 'height'][at], Number(side)])));

const isVideo = ({ stream }) => stream.kind === 'video';
/** The groups of the list: our own video, that of profiles that were in the camera before, and what is not video. */
const GROUPS = [
  { has: (one) => isVideo(one) && one.stream.profile !== 'camera' },
  { title: 'stream.given', has: (one) => isVideo(one) && one.stream.profile === 'camera' },
  { title: 'camera.others', none: 'stream.none.others', has: (one) => !isVideo(one) },
];

/** What the page calls a stream: one of several of a kind also has the name that the camera gives it. */
export function streamName({ stream }, streams) {
  if (stream.kind === 'video') return stream.name;
  const kind = t(`stream.kind.${stream.kind}`);
  return streams.filter((one) => one.stream.kind === stream.kind).length === 1 ? kind : `${kind}: ${stream.name}`;
}

/** A profile that was in the camera before is never changed, so nothing can be wished of it, nor of what is not video. */
function fields({ profile, kind }) {
  const automatic = [AUTOMATIC, t('stream.automatic')];
  const transport = { key: 'transport', kind: 'select', label: label('transport'), usual: 'udp', options: TRANSPORTS.map((way) => [way, t(`transport.${way}`)]) };
  const always = { key: 'always_runs', kind: 'switch', label: label('always_runs'), usual: false };
  if (profile !== 'ours' || kind !== 'video') return [transport, always];
  const amount = (key, given) => ({ key, kind: 'amount', label: label(key), placeholder: automatic[1], usual: 0, least: 1, rare: true, ...given });
  return [
    { key: 'size', kind: 'select', label: t('stream.size'), usual: AUTOMATIC, options: [automatic, ...SIZES.map(([width, height]) => sizeText({ width, height })).map((size) => [size, size])] },
    { key: 'codec', kind: 'select', label: label('codec'), usual: AUTOMATIC, options: [automatic, ...CODECS.map((codec) => [codec, t(`codec.${codec}`)])] },
    transport,
    amount('rate', { unit: t('stream.unit.rate'), most: 120 }),
    amount('kilobits', { unit: 'kbit/s', most: 200_000 }),
    amount('gop', { most: 1000 }),
    { ...always, rare: true },
  ];
}

const valuesOf = ({ stream: { wish, always_runs: always }, transport }) => ({
  codec: wish.codec ?? AUTOMATIC,
  size: wish.size ? sizeText(wish.size) : AUTOMATIC,
  rate: wish.rate ?? 0,
  kilobits: wish.kilobits ?? 0,
  gop: wish.gop ?? 0,
  transport,
  always_runs: always,
});

/** What the list says of a stream, each in a column of its own (areas.css). */
const COLUMNS = ['uses', 'offer', 'transport', 'rate'];
const HEADS = { uses: 'stream.uses', offer: 'stream.offer', transport: 'action.stream.set.transport.label', rate: 'stream.rate.now' };

/** A stream: its line in the list and its panel. `choose(id)` opens it, or none. */
function one(app, first, { changed, again, choose }) {
  let { stream } = first;
  const { id, kind } = stream;
  const cells = Object.fromEntries(COLUMNS.map((name) => [name, h('span', { class: `of-${name}` })]));
  const [name, title] = [h('span', { class: 'title' }), caption('')];
  const [mark, state] = [stateMark(), stateMark()];
  const cause = stateCause(again());
  const facts = Object.fromEntries(['uses', 'offer', 'rate'].map((key) => [key, value('')]));
  const strips = Object.entries(facts).map(([key, text]) => h('div', { class: 'row' }, h('span', { class: 'grow' }, t(HEADS[key])), text));
  const form = editor(fields(stream), {
    async save({ size, ...changes }) {
      const problem = await app.acts.save('stream.set', stream, { ...changes, ...(size && sides(size)) });
      if (problem === undefined) await changed();
      return problem;
    },
  });
  const panel = h('section', { id: `stream-${id}`, hidden: true },
    h('div', { class: 'caprow' }, title, state.el, h('button', { class: 'round', type: 'button', 'aria-label': t('action.close'), 'data-tip': t('action.close'), onclick: () => choose('') }, h('ak-icon', { name: 'close' }))),
    cause.el, group(strips),
    kind === 'video' ? stream.profile === 'camera' && h('p', { class: 'hint' }, t('stream.not_ours'))
      : h('p', { class: 'hint' }, t(`stream.recorded.${kind}`, { option: t(`action.rule.set.${kind}.label`) })),
    h('div', { class: 'apart' }, form.el));
  const row = h('button', { class: 'row stream', type: 'button', 'aria-expanded': 'false', 'aria-controls': panel.id, onclick: () => choose(panel.hidden ? id : '') },
    name, COLUMNS.map((column) => cells[column]), h('span', { class: 'pocket' }, mark.el));
  return {
    row,
    panel,
    settings: () => form.settings.map((setting) => ({ ...setting, place: `${t('area.streams')}, ${title.textContent}`, id })),
    open(on) {
      panel.hidden = !on;
      row.setAttribute('aria-expanded', String(on));
    },
    /** `now`: what it does at this moment, see `streamState`. Gives whether it has a problem. */
    update(shown, { text, isRecorded, now }) {
      ({ stream } = shown);
      const uses = [...(isRecorded ? ['recording'] : []), ...shown.uses];
      const says = {
        uses: uses.length ? uses.map((use) => t(`stream.use.${use}`)).join(', ') : t('stream.use.none'),
        offer: offerText(stream.offer) || t('stream.offer.unknown'),
        transport: t(`transport.${shown.transport}`),
        rate: now?.bits ? rateText(now.bits) : '',
      };
      for (const column of COLUMNS) setText(cells[column], says[column]);
      for (const [key, el] of Object.entries(facts)) setText(el, says[key]);
      strips.at(-1).hidden = !says.rate;
      setText(name, text);
      setText(title, text);
      const how = streamState(shown.state, now);
      mark.update(how);
      state.update(how);
      cause.update(how);
      form.update(valuesOf(shown));
      return how.state === 'failed';
    },
  };
}

/** `changed()` reads the camera again. `again()` makes the button that has the device tried again. `choose(id)`: a stream is to be opened, or none. */
export function cameraStreams(app, given) {
  const parts = new Map();
  let opened = '';
  const lists = GROUPS.map(({ title, none, has }) => {
    const list = group();
    const nothing = none && h('p', { class: 'hint' }, t(none));
    const head = title && h('div', { class: 'streams-of' }, t(title));
    return { has, list, head, nothing, el: h('div', { role: 'group', 'aria-label': t(title ?? 'camera.video') }, head, list, nothing) };
  });
  const heads = h('div', { class: 'stream stream-heads', 'aria-hidden': 'true' }, h('span', {}, t('stream.name')), COLUMNS.map((name) => h('span', { class: `of-${name}` }, t(HEADS[name]))), h('span', {}, t('view.parts')));
  const all = h('div', { class: 'streams' }, heads, lists.map(({ el }) => el));
  const panels = h('aside', { class: 'stream-panel' });
  const split = h('ak-split', { class: 'no-panel', value: 58, min: 40, max: 70, label: t('stream.panel.resize'), store: 'bh.app.streams' }, all, panels);
  const none = group(h('div', { class: 'row' }, h('span', { class: 'grow' }, t('stream.none'))));

  function open(id) {
    // The focus was in what goes away now.
    if (opened !== id && parts.get(opened)?.panel.contains(document.activeElement)) parts.get(opened).row.focus();
    opened = id;
    for (const [each, part] of parts) part.open(each === id);
    split.classList.toggle('no-panel', !parts.has(id));
  }

  return {
    el: h('div', {}, split, none),
    open,
    settings: () => [...parts.values()].flatMap((part) => part.settings()),
    /** `running`: what each stream does at this moment, by its id. Gives whether one of them has a problem. */
    update(streams, does, running) {
      const recorded = recordedOf(streams, does);
      let isBad = false;
      for (const [id, part] of parts) {
        if (streams.some(({ stream }) => stream.id === id)) continue;
        part.row.remove();
        part.panel.remove();
        parts.delete(id);
      }
      for (const { has, list, head, nothing, el } of lists) {
        const shown = streams.filter(has);
        shown.forEach((stream, at) => {
          const { id } = stream.stream;
          if (!parts.has(id)) {
            parts.set(id, one(app, stream, given));
            panels.append(parts.get(id).panel);
          }
          const part = parts.get(id);
          if (list.children[at] !== part.row) list.insertBefore(part.row, list.children[at] ?? null);
          isBad = part.update(stream, { text: streamName(stream, streams), isRecorded: recorded.has(id), now: running.get(id) }) || isBad;
        });
        el.hidden = !shown.length && !nothing;
        if (head) head.hidden = el.hidden;
        if (nothing) nothing.hidden = shown.length > 0;
      }
      split.hidden = !streams.length;
      none.hidden = streams.length > 0;
      open(opened);
      return isBad;
    },
  };
}

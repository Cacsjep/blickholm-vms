// The streams of a camera: what each is for, how it is, and what is wanted of it.
import { h, setText } from '../../../js/dom.js';
import { t } from '../../../js/lang.js';
import { offerText, sizeText } from '../does.js';
import { editor } from '../form.js';
import { streamState } from '../states.js';
import { caption, value } from '../../../js/ui.js';
import { beside, section } from './detail.js';
import { stateCause, stateMark } from './strips.js';

const CODECS = ['h264', 'h265', 'av1', 'mjpeg'];
const TRANSPORTS = ['udp', 'tcp', 'http', 'secure'];
const SIZES = [[3840, 2160], [2560, 1440], [1920, 1080], [1280, 720], [960, 540], [640, 360]];
const AUTOMATIC = 'automatic';
const label = (key) => t(`action.stream.set.${key}.label`);
const sides = (size) => (size === AUTOMATIC ? { width: 0, height: 0 } : Object.fromEntries(size.split(' × ').map((side, at) => [['width', 'height'][at], Number(side)])));

/** A profile that was in the camera before is never changed, so nothing can be wished of it, nor of what is not video. */
function fields({ profile, kind }) {
  const automatic = [AUTOMATIC, t('stream.automatic')];
  const wishes = [
    { key: 'codec', kind: 'select', label: label('codec'), options: [automatic, ...CODECS.map((codec) => [codec, t(`codec.${codec}`)])] },
    { key: 'size', kind: 'select', label: t('stream.size'), options: [automatic, ...SIZES.map(([width, height]) => sizeText({ width, height })).map((size) => [size, size])] },
    { key: 'rate', kind: 'amount', label: label('rate'), placeholder: automatic[1], unit: t('stream.unit.rate'), least: 1, most: 120 },
    { key: 'kilobits', kind: 'amount', label: label('kilobits'), placeholder: automatic[1], unit: 'kbit/s', least: 1, most: 200_000 },
    { key: 'gop', kind: 'amount', label: label('gop'), placeholder: automatic[1], least: 1, most: 1000 },
  ];
  return [
    ...(profile === 'ours' && kind === 'video' ? wishes : []),
    { key: 'transport', kind: 'select', label: label('transport'), options: TRANSPORTS.map((way) => [way, t(`transport.${way}`)]) },
    { key: 'always_runs', kind: 'switch', label: label('always_runs') },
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

function one(app, first, changed, again) {
  let { stream } = first;
  const { kind } = stream;
  const isVideo = kind === 'video';
  const name = caption('');
  const offer = value('');
  const uses = value('');
  const mark = stateMark();
  const cause = stateCause(again());
  const form = editor(fields(stream), {
    async save({ size, ...changes }) {
      const problem = await app.acts.save('stream.set', stream, { ...changes, ...(size && sides(size)) });
      if (problem === undefined) await changed();
      return problem;
    },
  });
  return {
    el: section(name, mark.el, cause.el, h('div', { class: 'group' },
      h('div', { class: 'row' }, h('span', { class: 'grow' }, t('stream.uses')), uses),
      h('div', { class: 'row' }, h('span', { class: 'grow' }, t('stream.offer')), offer)),
    isVideo ? stream.profile === 'camera' && h('p', { class: 'hint' }, t('stream.not_ours'))
      : h('p', { class: 'hint' }, t(`stream.recorded.${kind}`, { option: t(`action.rule.set.${kind}.label`) })),
    h('div', { class: 'apart' }, form.el)),
    /** `place`: the how manieth of its kind it is, `among` how many. `now`: what it does at this moment, see `streamState`. */
    update(shown, does, { place, among, now }) {
      ({ stream } = shown);
      const title = isVideo ? stream.name : t(`stream.kind.${kind}`);
      setText(name, isVideo || among === 1 ? title : `${title}: ${stream.name}`);
      setText(offer, offerText(stream.offer) || t('stream.offer.unknown'));
      // Of several sound or metadata streams the first one is recorded. A rule names both by the words of `kind`.
      const isRecorded = does.some(({ rule, stream: id }) => (isVideo ? id === stream.id : place === 0 && rule.record[kind]));
      const all = [...(isRecorded ? ['recording'] : []), ...shown.uses];
      setText(uses, all.length ? all.map((use) => t(`stream.use.${use}`)).join(', ') : t('stream.use.none'));
      const state = streamState(shown.state, now);
      mark.update(state);
      cause.update(state);
      form.update(valuesOf(shown));
    },
  };
}

/** The streams of `kinds`, in that order, or the sentence that there are none. */
function streamList(app, kinds, nothing, changed, again) {
  const list = beside();
  const none = h('div', { class: 'group' }, h('div', { class: 'row' }, h('span', { class: 'grow' }, nothing)));
  const parts = new Map();
  return {
    el: h('div', {}, list, none),
    update(streams, does, running) {
      const groups = kinds.map((kind) => streams.filter(({ stream }) => stream.kind === kind));
      const shown = groups.flatMap((group) => group.map((one, place) => ({ one, place, among: group.length })));
      const ids = new Set(shown.map(({ one: { stream } }) => stream.id));
      for (const [id, part] of parts) {
        if (ids.has(id)) continue;
        part.el.remove();
        parts.delete(id);
      }
      shown.forEach(({ one: stream, place, among }, at) => {
        const { id } = stream.stream;
        if (!parts.has(id)) parts.set(id, one(app, stream, changed, again));
        const part = parts.get(id);
        if (list.children[at] !== part.el) list.insertBefore(part.el, list.children[at] ?? null);
        part.update(stream, does, { place, among, now: running.get(id) });
      });
      none.hidden = shown.length > 0;
    },
  };
}

/** `changed()` reads the camera again. `again()` makes the button that has the device tried again. */
export function cameraStreams(app, changed, again) {
  const video = streamList(app, ['video'], t('stream.none'), changed, again);
  const others = streamList(app, ['sound', 'metadata'], t('stream.none.others'), changed, again);
  return {
    video: video.el,
    others: others.el,
    /** `running`: what each stream does at this moment, by its id. */
    update(...now) {
      video.update(...now);
      others.update(...now);
    },
  };
}

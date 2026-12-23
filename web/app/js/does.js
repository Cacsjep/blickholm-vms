// What a camera does and why, as sentences: from the rules that reach it (`does` of `sensor.show`). No page.
import { count, number, t } from '../../js/lang.js';

/** One rule in a sentence. */
export function doesText({ rule, stream, storage, storage_name: name, days }) {
  if (!stream) return t('does.no_stream', { rule: rule.name });
  if (!storage) return t('does.no_storage', { rule: rule.name });
  return t(`does.${rule.while}`, { rule: rule.name, days: count('does.days', days), storage: name });
}

/** What is not as the rule says, or an empty text. */
export function doesWarning({ rule, storage, storage_name: name, is_other_storage: isOther }) {
  return isOther && storage ? t('does.other_storage', { wanted: rule.record.storage, storage: name }) : '';
}

/** All of it for one camera in one text. */
export const allDoes = (does) => (does.length ? does.map(doesText).join(' ') : t('does.nothing'));

/** What a rule does, for the list of the rules: for which cameras, when, and for how long. */
export function ruleText({ cameras, but_not: butNot, while: lasts, record }) {
  const which = cameras.which === 'any' ? t('rule.for.any') : count('rule.for.these', cameras.sensors.length);
  const parts = [t(`rule.records.${lasts}`, { which }), butNot.length && count('rule.for.but', butNot.length), record.days && count('rule.keeps', record.days)];
  return parts.filter(Boolean).join(' ');
}

const CHANNELS = { 1: 'stream.mono', 2: 'stream.stereo' };

/** What a stream sends in one line: `1920 × 1080, H.265, 25 pictures a second` or `G.711, 8 kHz, mono`. */
export function offerText({ codec, size, rate, sample_rate: sampled, channels }) {
  const parts = [
    size && sizeText(size), codec && t(`codec.${codec}`), rate && t('stream.fps', { n: rate }),
    sampled && t('stream.khz', { n: number(sampled / 1000) }), channels && t(CHANNELS[channels] ?? 'stream.channels', { n: channels }),
  ];
  return parts.filter(Boolean).join(', ');
}

/** The sides are no amounts, so they get no marks between their digits. */
export const sizeText = ({ width, height }) => `${width} × ${height}`;

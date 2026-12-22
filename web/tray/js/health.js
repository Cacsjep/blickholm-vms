// What the health of the service means for the reader: plain functions over the status.
import { activityText, errorText, t } from '../../js/lang.js';

/** Nothing broke: somebody has to enter something first. */
const NOT_SET = ['database.not_set', 'management.not_set'];

export const isNotSet = (part) => part.state === 'failed' && NOT_SET.includes(part.why.code);

/** The whole service as one badge: `{ text, tone }`. */
export function overall({ state, restarting }) {
  if (restarting) return { text: t('state.restarting'), tone: 'warn' };
  if (state.failure) return { text: t('state.unreachable'), tone: 'bad' };
  if (!state.status) return { text: t('state.reading'), tone: '' };
  const { parts } = state.status;
  if (parts.some((part) => part.state === 'failed' && !isNotSet(part))) return { text: t('state.problem'), tone: 'bad' };
  if (parts.some(isNotSet)) return { text: t('state.setup'), tone: 'warn' };
  if (parts.some((part) => part.state === 'working')) return { text: t('state.working'), tone: 'warn' };
  return { text: t('state.running'), tone: 'on' };
}

export function partBadge(part) {
  if (isNotSet(part)) return { text: t('part.state.not_set'), tone: 'warn' };
  if (part.state === 'failed') return { text: t('part.state.failed'), tone: 'bad' };
  if (part.state === 'working') return { text: t('part.state.working'), tone: 'warn' };
  return { text: t('part.state.ok'), tone: 'on' };
}

/** What the part does or why it failed; empty when it is well. */
export function partText(part) {
  if (part.state === 'failed') return errorText(part.why);
  return part.state === 'working' ? activityText(part.what) : '';
}

export const findPart = (state, name) => state.status?.parts.find((part) => part.name === name);

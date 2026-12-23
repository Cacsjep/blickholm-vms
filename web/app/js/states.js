// How a device, a camera or a stream is, in words: `{ state, step, error }` of the service becomes a badge and a
// sentence. Plain functions, no page.
import { errorText, t } from '../../js/lang.js';

/** `off` is a tone of the tree only: such an icon is paler than the others. A badge knows it not and has no arc. */
const TONES = { off: 'off', waiting: 'warn', applying: 'warn', applied: 'on', recording: 'on', failed: 'bad' };

/** The step the recording server is in. One the page does not know is only "connecting". */
export function stepText(step) {
  const key = `view.step.${step}`;
  const text = t(key);
  return text === key ? t('view.step.connect') : text;
}

export const thingBadge = ({ state }) => ({ text: t(`thing.state.${state}`), tone: TONES[state] ?? '' });

/**
 * How a stream is: what the recording server last reported about its settings (`state`), and what it does at this
 * moment (`now`, one of the `streams` of `stream.state`, or nothing when that is not known).
 */
export function streamState(state, now) {
  if (state.state !== 'applied' || !now) return state;
  const error = now.given_up ?? now.error ?? now.recording_error;
  if (error) return { state: 'failed', step: now.step, error };
  return now.recording ? { state: 'recording' } : state;
}

/** The same with its cause or its step, for a tooltip. */
export function thingState(state) {
  const { text, tone } = thingBadge(state);
  const cause = state.state === 'failed' ? errorText(state.error) : state.state === 'applying' && stepText(state.step);
  return { text: cause ? t('tree.state.cause', { state: text, cause }) : text, tone };
}

/** What a device tells beside its state, `[{ code, values, error }]`: it works, but somebody should know. */
export const noticeTexts = (notices) => (notices ?? []).map(errorText);

/** What anybody in the network could read of a device: a sentence for each, and nothing is stopped by it. */
export function unprotected({ seen, driver }) {
  const open = seen?.open ?? {};
  const connection = open.control || open.video;
  return [open.password && t('device.open.password'), connection && t(`device.open.connection.${driver === 'rtsp' ? 'rtsp' : 'any'}`)].filter(Boolean);
}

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

/** That anybody in the network could read the password of a device: a sentence, or none. */
export const unprotected = ({ seen }) => (seen?.open?.password ? [t('device.open.password')] : []);

/** That its connection is not encrypted: a sentence, or none. Only whoever adds the device is told, not its pages. */
export function unencrypted({ seen, driver }) {
  const { control, video } = seen?.open ?? {};
  return control || video ? [t(`device.open.connection.${driver === 'rtsp' ? 'rtsp' : 'any'}`)] : [];
}

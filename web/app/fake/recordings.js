// What the fake recording servers have on their disks, worked out from the time: nothing is kept. Each
// camera has a gap of some minutes in every hour, and older recordings than three days were deleted.
const SECOND = 1000;
const MINUTE = 60 * SECOND;
const DAYS = 3 * 24 * 60 * MINUTE;
/** The length of a group: from one start point to the next. */
export const GROUP = 2 * SECOND;
const GAP_MINUTES = 6;
/** The camera with this number was never recorded. */
const NEVER = 9;

/** `number`: that of the camera. */
const isOn = (number, minute) => number !== NEVER && (minute + number * 7) % 60 >= GAP_MINUTES;
const oldest = () => Math.floor((Date.now() - DAYS) / MINUTE);
const newest = () => Math.floor((Date.now() - 5 * SECOND) / GROUP) * GROUP;

export const isMotion = (number, time) => Math.floor(time / (10 * SECOND)) % (7 + number) === 0;

/** Whether the group that begins at `time` is there. */
export function hasGroup(number, time) {
  const minute = Math.floor(time / MINUTE);
  return minute >= oldest() && time < newest() && isOn(number, minute);
}

/** The start of the nearest group on (1) or back (-1) from the one at `time`, that one included; null without one. */
export function nearestGroup(number, time, direction) {
  let at = Math.floor(time / GROUP) * GROUP;
  if (direction > 0) at = Math.max(at, oldest() * MINUTE);
  else at = Math.min(at, newest() - GROUP);
  while (at < newest() && at >= oldest() * MINUTE) {
    if (hasGroup(number, at)) return at;
    const minute = Math.floor(at / MINUTE);
    at = direction > 0 ? (minute + 1) * MINUTE : minute * MINUTE - GROUP;
  }
  return null;
}

/** The gap round a time without recordings, as the `position` message has it. */
export function gapAt(number, time) {
  if (time >= newest() || number === NEVER) return null;
  const reason = time < oldest() * MINUTE ? 'deleted' : 'no_motion';
  const [from, to] = [nearestGroup(number, time, -1), nearestGroup(number, time, 1)];
  return { reason, from: from && new Date(from + GROUP).toISOString(), to: to && new Date(to).toISOString() };
}

/** The value of `archive.timeline`. */
export function timeline(number, from, to) {
  const spans = [];
  const motion = [];
  const end = Math.min(to, newest());
  for (let minute = Math.max(oldest(), Math.floor(from / MINUTE)); minute * MINUTE < end; minute += 1) {
    const [start, stop] = [minute * MINUTE, Math.min(end, (minute + 1) * MINUTE)];
    const kind = isOn(number, minute) ? 'recorded' : 'gap';
    const last = spans.at(-1);
    if (last?.kind === kind) last.to = stop;
    else spans.push({ from: start, to: stop, kind, reason: kind === 'gap' ? 'no_motion' : null });
    if (kind === 'recorded' && isMotion(number, start)) motion.push({ from: start, to: start + 10 * SECOND });
  }
  const before = nearestGroup(number, from - GROUP, -1);
  return { spans, motion, before: before && before + GROUP, after: nearestGroup(number, to, 1) };
}

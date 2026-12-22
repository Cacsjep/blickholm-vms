// What was recorded, from the action `archive.timeline`: the rows of the timeline and where a jump goes.
// All times here are milliseconds since 1970.
import { readEach } from '../act.js';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
/** A jump that ends this close to a recording stays where it is. */
const NEAR = 1000;
/** The last seconds of a recording that a jump back over a gap shows. */
const TAIL = 5000;

const pairs = (spans = []) => spans.map(({ from, to }) => [from, to]);

/**
 * The recordings of each camera from one time to another, by its id: `{ recorded, motion, before, after }`
 * with spans `[from, to]`, the end of the last recording before and the start of the first one after, or
 * `{ problem }`.
 */
export async function readRows(ids, from, to) {
  const results = await readEach('archive.timeline', ids, { from: Math.max(0, Math.round(from)), to: Math.max(1, Math.round(to)) });
  return new Map(results.map(({ target, state, value, error }) => [target, state === 'failed' ? { problem: error } : {
    recorded: pairs(value.spans.filter((span) => span.kind === 'recorded')),
    motion: pairs(value.motion),
    before: value.before ?? null,
    after: value.after ?? null,
  }]));
}

const readable = (rows) => [...rows.values()].filter((row) => !row.problem);
const best = (pick, times) => {
  const known = times.filter((time) => time !== null);
  return known.length ? pick(...known) : null;
};

/** The start of the next recording after a time, or of the last one before it with `isBack`; null when there is none. */
export async function neighbour(ids, time, isBack) {
  if (!isBack) {
    const rows = readable(await readRows(ids, time, time + DAY));
    const starts = rows.flatMap((row) => row.recorded.map(([from]) => from)).filter((from) => from > time + NEAR);
    return best(Math.min, [...starts, ...rows.map((row) => row.after)]);
  }
  const startIn = (rows) => best(Math.max, rows.flatMap((row) => row.recorded.map(([from]) => from)).filter((from) => from < time - NEAR));
  const rows = readable(await readRows(ids, time - DAY, time));
  // A span that reaches out of what was asked for begins earlier.
  const here = startIn(rows);
  if (here !== null && here > time - DAY) return here;
  const end = here ?? best(Math.max, rows.map((row) => row.before));
  return end === null ? null : startIn(readable(await readRows(ids, end - DAY, end)));
}

/** Where a jump to a time goes on to when no camera recorded there, or null when it can stay. */
export async function pastGap(ids, time, isBack) {
  const all = await readRows(ids, time - MINUTE / 2, time + MINUTE / 2);
  const rows = readable(all);
  // A camera that could not be read may have a recording there.
  if (rows.length < ids.length) return null;
  const spans = rows.flatMap((row) => row.recorded);
  if (spans.some(([from, to]) => from - NEAR <= time && time <= to + NEAR)) return null;
  const on = best(Math.min, [...spans.map(([from]) => from).filter((from) => from > time), ...rows.map((row) => row.after)]);
  const back = best(Math.max, [...spans.map(([, to]) => to).filter((to) => to < time), ...rows.map((row) => row.before)]);
  if (isBack && back !== null) return back - TAIL;
  return on;
}

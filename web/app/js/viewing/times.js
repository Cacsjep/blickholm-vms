// Times as the viewing area says them.
import { count, date, time } from '../../../js/lang.js';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** How long ago something was: "20 seconds", "3 minutes", "2 hours". */
export function ageText(ms) {
  if (ms < MINUTE) return count('age.second', Math.max(1, Math.round(ms / 1000)));
  if (ms < HOUR) return count('age.minute', Math.round(ms / MINUTE));
  return count('age.hour', Math.round(ms / HOUR));
}

export const momentText = (ms) => `${date(ms / 1000)}  ${time(ms / 1000)}`;

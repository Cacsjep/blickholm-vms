// The cameras of the fake system. What is wrong with one stands in its number.
import { idOf } from './data.js';

const FIRST = 7000;

/** The cameras with a trouble of their own: how they answer, by their number. */
const TROUBLES = { 11: 'starting', 12: 'waiting', 13: 'codec', 14: 'refused', 15: 'last_known', 16: 'slow' };

/** `number`: 1 to 10 are well, 9 was never recorded; the others see above. */
export const camera = (number, name, server) => ({ id: idOf(FIRST + number), name, server });

/** The number of a camera and how it answers. */
export function readTrouble(id) {
  const number = Number(id.slice(-12)) - FIRST;
  return { number, how: TROUBLES[number] ?? null };
}

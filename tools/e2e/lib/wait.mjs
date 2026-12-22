// Waiting for a condition with a time limit, and how a failed expectation is told.
import { setTimeout as sleep } from 'node:timers/promises';

const LOOK_EVERY = 100;

/** Aborted by Ctrl+C. Whatever waits then ends, so that the cleaning up can begin. */
export const stopping = new AbortController();

/** What was expected and what was there instead. `advice`: what the reader can do. */
export class Failure extends Error {
  constructor(expected, found, advice = '') {
    super(`expected ${expected}; found: ${found}`);
    Object.assign(this, { expected, found, advice });
  }
}

export function goOn() {
  if (stopping.signal.aborted) throw new Failure('the test to run to its end', 'it was stopped');
}

/**
 * Asks `probe` until it returns, and gives what it returned. An `Error` it throws says what is there
 * so far and means "not yet"; a `Failure` ends the waiting at once. `limit` is in milliseconds.
 */
export async function until(expected, limit, probe) {
  const end = Date.now() + limit;
  for (;;) {
    goOn();
    let found;
    try {
      return await probe();
    } catch (problem) {
      if (problem instanceof Failure) throw problem;
      found = problem.message;
    }
    if (Date.now() >= end) throw new Failure(`${expected} within ${limit / 1000} s`, found);
    await sleep(LOOK_EVERY);
  }
}

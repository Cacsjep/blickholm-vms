// How good a password is, said plainly. Plain functions, no page.

/** The rule of the service (`bh-model`, `user.rs`): only the length counts. */
export const SHORTEST = 10;
export const LONGEST = 256;
export const LONGEST_NAME = 64;

const GOOD = 14;
const VERY_GOOD = 20;
/** Fewer different characters than this are a pattern, not a password. */
const FEW = 5;

const length = (text) => [...text].length;

/** The key of a sentence and its values, or null for an empty password. */
export function strength(password, name) {
  const long = length(password);
  if (!long) return null;
  if (long < SHORTEST) return { key: 'password.short', n: SHORTEST - long };
  if (long > LONGEST) return { key: 'password.long', n: LONGEST };
  const plain = password.toLowerCase();
  const own = name.trim().toLowerCase();
  if (length(own) > 2 && plain.includes(own)) return { key: 'password.has_name' };
  if (new Set(plain).size < FEW) return { key: 'password.repeats' };
  if (/^(?:0?1234567890?|qwert|passwor[dt])/.test(plain)) return { key: 'password.common' };
  if (long < GOOD) return { key: 'password.fair' };
  return { key: long < VERY_GOOD ? 'password.good' : 'password.very_good' };
}

export function isAllowed(password) {
  return length(password) >= SHORTEST && length(password) <= LONGEST;
}

export function isName(name) {
  return length(name) > 0 && length(name) <= LONGEST_NAME && !/\p{Cc}/u.test(name);
}

// Asking the management server. An answer that says nobody is signed in leads back to the sign-in,
// wherever it was asked from.
import { ApiFailure, call } from '../../js/api.js';

/** Codes whose usual text speaks of the tray app, with the code of the text for this page. */
const OWN_TEXT = {
  'page.no_answer': 'web.no_answer',
  'page.bad_answer': 'web.bad_answer',
  'http.not_found': 'web.not_found',
};

let signedOut = () => {};

/** `fn` runs whenever a request finds the session ended. */
export function onSignedOut(fn) {
  signedOut = fn;
}

export const isSignedOut = (problem) => problem.code === 'session.none';

/** Resolves to the JSON of the answer. `quiet`: the caller deals with a missing session itself. */
export async function ask(method, path, body, { quiet = false, limit } = {}) {
  try {
    return await call(method, path, body, limit ? { limit } : {});
  } catch (problem) {
    if (problem instanceof ApiFailure && OWN_TEXT[problem.code]) problem.code = OWN_TEXT[problem.code];
    if (isSignedOut(problem) && !quiet) signedOut();
    throw problem;
  }
}

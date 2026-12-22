// Asking a service. The kit's own request helper is made for an app on a camera and drops the code
// and the values of an error, so requests go through here.

const USUAL_LIMIT = 35_000;

let transport = network;

/** Every request goes to `fn(method, path, body, signal)`, which gives `{ status, doc }`. For fake data. */
export function setTransport(fn) {
  transport = fn;
}

/** A refusal or a missing answer. `errorText` of lang.js makes the sentence for the reader. */
export class ApiFailure extends Error {
  constructor(status, answer) {
    super(answer?.error || answer?.code || '');
    this.status = status;
    this.code = typeof answer?.code === 'string' ? answer.code : '';
    this.values = answer?.values && typeof answer.values === 'object' ? answer.values : {};
    this.error = typeof answer?.error === 'string' ? answer.error : '';
  }
}

/** Resolves to the JSON of the answer, or null when it has none. Fails with an `ApiFailure`. */
export async function call(method, path, body, { limit = USUAL_LIMIT } = {}) {
  let answer;
  try {
    answer = await transport(method, path, body, AbortSignal.timeout(limit));
  } catch (problem) {
    if (problem.name === 'TimeoutError') {
      throw new ApiFailure(0, { code: 'page.timed_out', values: { seconds: String(limit / 1000) } });
    }
    throw new ApiFailure(0, { code: 'page.no_answer', values: { reason: problem.message } });
  }
  const { status, doc } = answer;
  if (status >= 200 && status < 300) return doc;
  if (doc?.code || doc?.error) throw new ApiFailure(status, doc);
  throw new ApiFailure(status, { code: 'page.bad_answer', values: { status: String(status) } });
}

async function network(method, path, body, signal) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const response = await fetch(path, {
    method,
    headers,
    signal,
    cache: 'no-store',
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let doc = null;
  try {
    doc = text ? JSON.parse(text) : null;
  } catch {
    // A page of something in between, not of the service: `call` says so by the status.
    if (response.ok) return { status: 502, doc: null };
  }
  return { status: response.status, doc };
}

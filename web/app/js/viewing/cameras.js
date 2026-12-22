// The cameras as the viewing area needs them. This is the one place that knows where they stand in the answer of
// the management server and which node of the tree is a camera.

/** What a camera is carried as when it is dragged out of the tree: a list of ids as JSON. */
export const CARRIED = 'application/x-bh-cameras';

/** Every camera the reader may see: `{ id, name, server }`, with the id of the recording server it is reached at,
 *  or null while it has none. The server sends no more than 2,000 and says `cameras_more` when there are more. */
export function camerasOf({ system }) {
  return (system?.cameras ?? []).map(({ id, name, server }) => ({ id, name, server: server ?? null }));
}

/** The camera behind a node of the tree, or null for every other node. */
export function cameraOf(state, { kind, id }) {
  return kind === 'sensor' ? camerasOf(state).find((camera) => camera.id === id) ?? null : null;
}

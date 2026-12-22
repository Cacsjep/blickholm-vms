// Building elements from code. Text always becomes a text node, so nothing that comes from a
// service or a person can turn into markup.

/**
 * Builds an element. `props`: `class`, handlers as `on<event>` functions, and attributes, where
 * null, undefined and false leave the attribute out.
 */
export function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(props || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (name === 'class') el.className = value;
    else if (typeof value === 'function') el.addEventListener(name.slice(2), value);
    else el.setAttribute(name, value === true ? '' : value);
  }
  el.append(...clean(kids));
  return el;
}

/** Puts `kids` in the place of everything in `el`. */
export function fill(el, ...kids) {
  el.replaceChildren(...clean(kids));
  return el;
}

/** Changes a text only when it is another one, so that a selection in it stays. */
export function setText(el, text) {
  if (el.textContent !== text) el.textContent = text;
}

function clean(kids) {
  return kids.flat(Infinity).filter((kid) => kid !== null && kid !== undefined && kid !== false);
}

// What runs inside the page: it is sent there as text, so it uses nothing from outside itself.
//
// A target says which element is meant, as a person would:
// - `{ label }`: the field with this caption
// - `{ css, name }`: an element by role, tag or attribute, and by the name a screen reader says
// - `within`: another target it lies in, optional

export function inPage() {
  const clean = (text) => (text ?? '').replace(/\s+/g, ' ').trim();
  const nameOf = (el) => clean(el.getAttribute('aria-label')) || clean(el.textContent);

  function isSeen(el) {
    const { width, height } = el.getBoundingClientRect();
    return width > 0 && height > 0 && el.checkVisibility({ visibilityProperty: true });
  }

  function describe({ label, css, name, within }) {
    const own = label === undefined ? `${css}${name === undefined ? '' : ` "${name}"`}` : `the field "${label}"`;
    return within ? `${own} in ${describe(within)}` : own;
  }

  function all(target) {
    const { label, css, name, within } = target;
    const roots = within ? all(within) : [document];
    const inside = (selector) => roots.flatMap((root) => [...root.querySelectorAll(selector)]);
    const found = label === undefined
      ? inside(css).filter((el) => name === undefined || nameOf(el) === name)
      : inside('label').filter((el) => clean(el.textContent) === label).map((el) => el.control).filter(Boolean);
    return found.filter(isSeen);
  }

  function one(target) {
    const found = all(target);
    if (found.length !== 1) throw new Error(`${describe(target)} is there ${found.length} times`);
    return found[0];
  }

  const frame = () => new Promise(requestAnimationFrame);

  /** The middle of an element that stands still, is not disabled and has nothing over it. */
  async function place(target) {
    const el = one(target);
    el.scrollIntoView({ block: 'center', inline: 'nearest' });
    const before = el.getBoundingClientRect();
    await frame();
    await frame();
    const now = el.getBoundingClientRect();
    if (before.x !== now.x || before.y !== now.y) throw new Error(`${describe(target)} is moving`);
    if (el.disabled) throw new Error(`${describe(target)} is disabled`);
    const x = now.x + now.width / 2;
    const y = now.y + now.height / 2;
    const top = document.elementFromPoint(x, y);
    if (!el.contains(top)) throw new Error(`${describe(target)} is covered by ${top ? `<${top.localName} class="${top.className}">` : 'nothing, it is out of sight'}`);
    return { x, y };
  }

  /** Whether an element that is seen has exactly this text of its own. */
  function hasText(text, within) {
    const root = within ? one(within) : document.body;
    return [root, ...root.querySelectorAll('*')].some((el) => {
      const own = [...el.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.data).join('');
      return clean(own) === text && isSeen(el);
    });
  }

  /** What a person sees, for a report. What is typed into a field is not part of it. */
  function seen(within) {
    const root = within ? one(within) : document.body;
    return clean(root.innerText).slice(0, 800);
  }

  /** Completes when what moves and ends has ended, so that a picture is not taken half way. */
  async function still() {
    const moving = document.getAnimations().filter((each) => Number.isFinite(each.effect?.getComputedTiming().endTime));
    const late = new Promise((resolve) => { setTimeout(resolve, 2_000); });
    await Promise.race([Promise.allSettled(moving.map((each) => each.finished)), late]);
    await frame();
  }

  globalThis.bhE2e = { all, one, place, hasText, seen, still, describe };
}

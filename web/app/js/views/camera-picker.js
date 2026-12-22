// Choosing cameras out of all there are: those that are chosen first, the others by a search. It is a control for a
// field of `editor`.
import { fill, h } from '../../../js/dom.js';
import { compare, count, t } from '../../../js/lang.js';
import { caption } from '../../../js/ui.js';
import { hasDevices } from '../servers.js';

/** So many are drawn; the search finds the others. */
const SHOWN = 100;

export function cameraPicker(app, title, changed) {
  const { store } = app;
  let chosen = [];
  /** Those that were chosen when the list was drawn for a search stand first and stay there under the pointer. */
  let first = new Set();
  const name = caption('');
  const search = h('ak-field', { type: 'search', label: t('picker.search'), placeholder: t('picker.search') });
  const list = h('div', { class: 'picker', role: 'group', 'aria-label': title });
  const el = h('div', {}, name, h('div', { class: 'bar' }, search), list);

  const deviceName = (camera) => store.things.device(store.things.sensor(camera.id)?.device)?.name ?? '';

  function draw() {
    const term = search.value.trim().toLowerCase();
    const all = store.state.system?.cameras ?? [];
    const known = new Set(all.map(({ id }) => id));
    // A chosen camera that could not be read is kept: it is not taken out of the rule unseen.
    const unread = chosen.filter((id) => !known.has(id)).map((id) => ({ id, name: t(store.things.isReadingAll ? 'page.reading' : 'view.gone.name') }));
    const fits = [...all, ...unread].map((camera) => ({ ...camera, of: deviceName(camera) }))
      .filter((camera) => !term || `${camera.name}\n${camera.of}`.toLowerCase().includes(term));
    fits.sort((a, b) => first.has(b.id) - first.has(a.id) || compare(a.name, b.name) || compare(a.of, b.of));
    name.textContent = `${title}: ${count('picker.chosen', chosen.length)}`;
    fill(list, fits.slice(0, SHOWN).map((camera) => {
      const text = camera.of && camera.of !== camera.name ? `${camera.name} (${camera.of})` : camera.name;
      const tick = h('ak-check', { checked: chosen.includes(camera.id) }, text);
      tick.addEventListener('change', (e) => {
        e.stopPropagation();
        chosen = e.detail ? [...chosen, camera.id] : chosen.filter((id) => id !== camera.id);
        name.textContent = `${title}: ${count('picker.chosen', chosen.length)}`;
        changed(chosen);
      });
      return tick;
    }), !fits.length && h('p', { class: 'hint' }, t(store.things.isReadingAll ? 'page.reading' : 'picker.none')));
  }

  function again() {
    first = new Set(chosen);
    draw();
  }

  search.addEventListener('input', again);
  // Everything is read when the list is first seen, and drawn as it comes in, for as long as it is in the page.
  const come = () => {
    if (el.isConnected) draw();
    if (!el.isConnected || !store.things.isReadingAll) store.removeEventListener('change', come);
  };
  const seen = new IntersectionObserver((entries) => {
    if (!entries.at(-1).isIntersecting) return;
    seen.disconnect();
    store.addEventListener('change', come);
    store.things.everything(store.state.system.servers.filter(hasDevices), () => el.isConnected);
  });
  seen.observe(el);

  return {
    el,
    set(value) {
      chosen = [...(value ?? [])];
      again();
    },
  };
}

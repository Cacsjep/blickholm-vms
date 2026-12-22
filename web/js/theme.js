// The theme of the page: that of the system, which it follows while it is open, or a chosen one.

export const THEMES = ['system', 'dark', 'light'];

const STORE = 'bh.theme';
const system = matchMedia('(prefers-color-scheme: light)');
const forced = new URLSearchParams(location.search).get('theme');

let chosen = forced ?? kept();
if (!THEMES.includes(chosen)) chosen = 'system';

export const theme = () => chosen;

/** A theme from the address (the gallery) counts for that window only: then nothing is kept. */
export function chooseTheme(name) {
  chosen = name;
  if (!forced) {
    try { localStorage.setItem(STORE, name); } catch { /* storage is off */ }
  }
  apply();
}

export function followSystemTheme() {
  system.addEventListener('change', apply);
  apply();
}

function apply() {
  const light = chosen === 'light' || (chosen === 'system' && system.matches);
  if (light) document.documentElement.setAttribute('data-theme', 'light');
  else document.documentElement.removeAttribute('data-theme');
}

function kept() {
  try { return localStorage.getItem(STORE); } catch { return null; }
}

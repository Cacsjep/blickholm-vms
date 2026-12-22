// Before the first paint: the theme of the address (the gallery) or the one chosen. Without one the
// system's counts. theme.js beside it does the same while the page is open.
(function () {
  var theme = new URLSearchParams(location.search).get('theme');
  try { theme = theme || localStorage.getItem('bh.theme'); } catch (e) { /* storage is off */ }
  var light = theme === 'light' || (theme !== 'dark' && matchMedia('(prefers-color-scheme: light)').matches);
  if (light) document.documentElement.setAttribute('data-theme', 'light');
})();

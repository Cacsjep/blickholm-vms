// Starts the page: the fake server when the address asks for one, the language, the theme, then
// the view that fits.
import '../../js/kit.js';
import '../../kit/elements/select.js';
import '../../kit/elements/show.js';
import { setTransport } from '../../js/api.js';
import { watchKitButtons } from '../../js/kit-texts.js';
import { startLanguage } from '../../js/lang.js';
import { followSystemTheme } from '../../js/theme.js';
import { App } from './app.js';
import { setMediaSocket } from './viewing/connection.js';
import './nodes/index.js';

const query = new URLSearchParams(location.search);
let start = {};
if (query.has('fake')) {
  const { fakeServer } = await import('../fake/fake.js');
  const fake = fakeServer(query.get('fake'), query);
  setTransport(fake.transport);
  setMediaSocket(fake.mediaSocket);
  start = fake.start;
  if (start.hash && !location.hash) history.replaceState(null, '', start.hash);
}

followSystemTheme();
await startLanguage();
watchKitButtons();
new App(document.getElementById('app'), start).open();

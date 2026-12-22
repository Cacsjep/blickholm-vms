// Starts the window: the fake service when the address asks for one, the language, the first
// status, then the view.
import '../../js/kit.js';
import { call, setTransport } from '../../js/api.js';
import { startLanguage } from '../../js/lang.js';
import { watchKitButtons } from '../../js/kit-texts.js';
import { followSystemTheme } from '../../js/theme.js';
import { fill } from '../../js/dom.js';
import { App } from './app.js';
import { Store } from './store.js';
import { runRestart } from './restart.js';
import { loading } from '../../js/ui.js';

const query = new URLSearchParams(location.search);
let fake = null;
if (query.has('fake')) {
  const { fakeService } = await import('../fake/fake.js');
  fake = fakeService(query.get('fake'));
  setTransport(fake.transport);
}

followSystemTheme();
// Without an answer the rights are not known: then nothing is switched off, and the service refuses.
const context = await call('GET', '/tray/context').then((doc) => doc ?? {}, () => ({}));
await startLanguage(context.lang);
watchKitButtons();
fill(document.getElementById('page'), loading());

const store = new Store();
await store.refresh();
const app = new App(store, context, query.get('open') ?? fake?.open);
app.start();
store.start();
if (fake?.restarts) runRestart(app);

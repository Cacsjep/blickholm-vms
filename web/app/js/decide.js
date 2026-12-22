// Asking first where something is lost, then letting the decision run.
import { t } from '../../js/lang.js';
import { ask as question, say } from '../../js/ui.js';

/** Resolves to whether it was done. A failure is shown where the server is shown. */
export async function decide(app, server, action) {
  const { decisions } = app;
  const { name } = server;
  if (action !== 'accept') {
    const text = t(action === 'refuse' && server.state === 'accepted' ? 'server.refuse.text.accepted' : `server.${action}.text`);
    const sure = await question({ title: t(`server.${action}.ask`, { name }), text, ok: t(`server.${action}`) });
    if (!sure) return false;
  }
  const done = await decisions.run(server, action);
  // Whoever signed out in the meantime is not told any more.
  if (done && action === 'remove' && app.decisions === decisions) say(t('server.removed', { name }));
  return done;
}

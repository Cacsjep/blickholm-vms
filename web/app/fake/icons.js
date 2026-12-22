// The scene of the icons: those of the nodes in 16, 20 and 32 px, and below them some of the kit's to
// compare with.
import '../../js/kit.js';
import { fill, h } from '../../js/dom.js';
import { startLanguage, t } from '../../js/lang.js';
import { caption, sign } from '../../js/ui.js';

const OWN = [['system', 'nav.system'], ['site', 'tree.site'], ['management', 'part.management'], ['recording', 'server.role.active'], ['failover', 'server.role.failover'], ['device', 'value.kind.device'], ['cctv', 'value.kind.sensor'], ['rules', 'nav.rules']];
const KIT = ['cog', 'folder', 'camera', 'home', 'chart'];

const line = (name, text) => h('div', { class: 'line' }, h('span', {}, text), [16, 20, 32].map((size) => sign(name, `px${size}`)));

await startLanguage();
fill(document.getElementById('icons'),
  caption('16, 20, 32 px'), OWN.map(([name, key]) => line(name, t(key))),
  caption('acapkit'), KIT.map((name) => line(name, name)));

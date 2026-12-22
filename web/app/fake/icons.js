// The scene of the icons: those of the nodes in 16, 20 and 32 px, and below them some of the kit's to
// compare with.
import '../../js/kit.js';
import { fill, h } from '../../js/dom.js';
import { startLanguage, t } from '../../js/lang.js';
import { caption, group, sign } from '../../js/ui.js';

const OWN = [['system', 'nav.system'], ['site', 'tree.site'], ['management', 'part.management'], ['recording', 'server.role.active'], ['failover', 'server.role.failover']];
const KIT = ['cog', 'folder', 'camera', 'home', 'chart'];

const strip = (name, text) => h('div', { class: 'row' }, h('span', { class: 'grow' }, text), h('span', { class: 'val' }, [16, 20, 32].map((size) => sign(name, `px${size}`))));

await startLanguage();
fill(document.getElementById('icons'),
  caption('16, 20, 32 px'), group(OWN.map(([name, key]) => strip(name, t(key)))),
  caption('acapkit'), group(KIT.map((name) => strip(name, name))));

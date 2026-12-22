// The system, and in it the viewing area, the rules and the sites. There is one site so far: the one of this management server.
import { t } from '../../../js/lang.js';
import { overview } from '../views/overview.js';
import { defineNode } from './registry.js';

const LOCAL = 'local';

defineNode('system', {
  label: () => t('nav.system'),
  icon: () => 'system',
  children: () => [{ kind: 'viewing' }, { kind: 'rules' }, { kind: 'site', id: LOCAL }],
  detail: overview,
});

defineNode('site', {
  label: ({ system }) => system.management.info.name,
  icon: () => 'site',
  children: () => ['management', 'recording', 'failover'].map((kind) => ({ kind, id: LOCAL })),
  detail: overview,
});

// The management server of a site.
import { t } from '../../../js/lang.js';
import { overallBadge } from '../servers.js';
import { managementView } from '../views/management.js';
import { defineNode } from './registry.js';

defineNode('management', {
  label: () => t('part.management'),
  icon: () => 'cog',
  badge: ({ system }) => overallBadge(system.management.parts),
  detail: managementView,
});

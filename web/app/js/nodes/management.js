// The management server of a site.
import { overall, partText } from '../../../js/health.js';
import { t } from '../../../js/lang.js';
import { managementView } from '../views/management.js';
import { defineNode } from './registry.js';

/** The state of the server, with the cause of the first part that is not well. */
function state({ system }) {
  const { parts } = system.management;
  const { text, tone } = overall({ state: { status: { parts } } });
  const why = parts.find((part) => part.state === 'failed') ?? parts.find((part) => part.state === 'working');
  return { text: why ? t('tree.state.cause', { state: text, cause: partText(why) }) : text, tone };
}

defineNode('management', { label: () => t('part.management'), icon: () => 'management', state, detail: managementView });

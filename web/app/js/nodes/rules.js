// The rules that say what is recorded. They hold for the whole system.
import { t } from '../../../js/lang.js';
import { rulesView } from '../views/rules.js';
import { defineNode } from './registry.js';

defineNode('rules', { label: () => t('nav.rules'), icon: () => 'rules', detail: rulesView });

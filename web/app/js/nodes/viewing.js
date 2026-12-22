// The viewing area: live pictures and recordings.
import { t } from '../../../js/lang.js';
import { ViewingArea } from '../viewing/view.js';
import { defineNode } from './registry.js';

defineNode('viewing', {
  label: () => t('nav.viewing'),
  icon: () => 'viewing',
  detail: (app) => new ViewingArea(app),
});

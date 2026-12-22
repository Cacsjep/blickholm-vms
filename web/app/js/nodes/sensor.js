// A camera under its device. The tree lets it be dragged into the viewing area (`viewing/cameras.js`).
import { thingState } from '../states.js';
import { cameraView } from '../views/camera.js';
import { defineNode } from './registry.js';

defineNode('sensor', {
  label: ({ things }, { id }) => things.sensor(id).name,
  icon: () => 'cctv',
  state: ({ things }, { id }) => thingState(things.sensor(id).state),
  detail: cameraView,
});

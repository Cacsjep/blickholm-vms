// A device under its recording server: the hardware, with its cameras below it.
import { thingState } from '../states.js';
import { deviceView } from '../views/device.js';
import { defineNode } from './registry.js';
import { withRest } from './rest.js';

defineNode('device', {
  isLazy: true,
  label: ({ things }, { id }) => things.device(id).name,
  icon: () => 'device',
  foundBy({ things }, { id }) {
    const { name, address } = things.device(id);
    return [name, address];
  },
  children: ({ things }, node) => withRest(things, node, things.sensorsOf(node.id).map(({ id }) => ({ kind: 'sensor', id }))),
  state: ({ things }, { id }) => thingState(things.device(id).state),
  detail: deviceView,
});

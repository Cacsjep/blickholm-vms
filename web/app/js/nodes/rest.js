// The line at the end of a list that is not read to its end. Coming to it reads on; after a failure it says why, and a
// press tries again.
import { errorText, t } from '../../../js/lang.js';
import { defineNode } from './registry.js';

const problemOf = ({ things }, { of }) => things.below(of).problem;

/** `nodes`, and behind them the line that stands for those that were not read yet. */
export function withRest(things, of, nodes) {
  if (things.below(of).isWhole) return nodes;
  return [...nodes, { kind: 'rest', id: `${of.kind}-${of.id}`, of: { kind: of.kind, id: of.id } }];
}

defineNode('rest', {
  label: (state, node) => t(problemOf(state, node) ? 'tree.unread' : 'page.reading'),
  icon: (state, node) => (problemOf(state, node) ? 'warn' : 'more'),
  foundBy: () => [],
  state(state, node) {
    const problem = problemOf(state, node);
    return problem && { text: errorText(problem), tone: 'bad' };
  },
  seen(state, node) {
    if (!problemOf(state, node)) state.things.more(node.of);
  },
  press: ({ things }, node) => things.more(node.of),
});

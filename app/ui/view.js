// What a tab holds. Every view answers the same few questions, so the shell
// (main.js) treats a routine, a table, a comparison and a page of links
// alike:
//
//   el          the element shown while the tab is the open one
//   kind        'welcome', 'listing', 'routine', 'tags', 'compare' or 'protection'
//   crumbs      the path above the editor, or null until it is known
//   ready       settles when the view knows its heading
//   drawn()     settles when its first content is on the page
//   count()     { drawings, lines } on the page, for the app's self-check
//   jump(position)    scrolls to a rung or line
//   markHits(operands)  marks the references to the tag whose uses are listed
//   dispose()   the tab was closed
//
// A view that draws rungs may also have `heading`, `whole()` (everything is
// on the page, for printing) and `loadRoles()`.

import { h } from './dom.js';

// A view that is drawn once and has nothing to jump to or mark: the parts
// above with answers that do nothing, for the view to replace as it needs.
export function stillView(kind, crumbs, props) {
  return {
    el: h('div', { class: 'view', tabindex: -1, ...props }),
    kind,
    crumbs,
    ready: Promise.resolve(),
    drawn: async () => {},
    count: () => ({ drawings: 0, lines: 0 }),
    jump: async () => {},
    markHits: () => {},
    dispose: () => {},
  };
}

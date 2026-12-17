// The project tree in the side bar. Rows below a closed row are not built
// until it is opened, so a project with thousands of routines costs only
// what is on screen.

import { h, add, clear } from './dom.js';

export const BADGE_CLASS = { LD: 'ld', LAD: 'ld', ST: 'st', SCL: 'st', FBD: 'fb', SFC: 'sf', IL: 'il', STL: 'il' };
const KIND_ICON = { tags: ['tg', 'T'], addOn: ['ao', 'A'], type: ['ty', 'D'], module: ['fo', '·'] };
const OPEN = '▾';
const CLOSED = '▸';
// A row's own padding, and how far each level stands in from the one above.
const ROW_PADDING = 8;
const INDENT = 14;

function icon(node) {
  if (node.badge) return h('span', { class: 'ic ' + (BADGE_CLASS[node.badge] || '') }, node.badge);
  const known = KIND_ICON[node.kind];
  return known ? h('span', { class: 'ic ' + known[0] }, known[1]) : null;
}

export function sameTarget(a, b) {
  if (!a || !b || a.type !== b.type) return false;
  if (a.type === 'routine') return a.routine === b.routine;
  return JSON.stringify(a.scope) === JSON.stringify(b.scope);
}

// Draws `nodes` into `container`. `onOpen(target)` is called for a click on
// a row that leads somewhere. Returns `select(target)`, which marks the row
// of what is open (opening its parents) or clears the mark.
export function renderTree(container, title, nodes, onOpen) {
  const rows = [];   // { node, row, parent, ensure }
  let selected = null;

  function build(list, depth, parent, into) {
    for (const node of list) {
      const hasChildren = node.children.length > 0;
      // A row with nothing under it and nowhere to lead (a module of the
      // I/O configuration) is read, not pressed.
      const leads = !!node.target || hasChildren;
      const twisty = h('span', { class: 'tw', 'aria-hidden': 'true' }, hasChildren ? (node.open ? OPEN : CLOSED) : '');
      const row = h('div', {
        class: 'it' + (leads ? '' : ' plain'),
        role: 'treeitem', tabindex: leads ? 0 : null, 'aria-expanded': hasChildren ? String(!!node.open) : null,
        title: node.label,
      }, twisty, icon(node), h('span', { class: 'lb' }, node.label), node.note ? h('span', { class: 'r' }, node.note) : null);
      row.style.paddingLeft = (ROW_PADDING + depth * INDENT) + 'px';
      const below = h('div', { role: 'group', hidden: !node.open });
      const entry = { node, row, parent, built: false };
      entry.ensure = () => {
        if (!entry.built && hasChildren) {
          entry.built = true;
          build(node.children, depth + 1, entry, below);
        }
      };
      entry.open = (open) => {
        if (!hasChildren) return;
        entry.ensure();
        below.hidden = !open;
        twisty.textContent = open ? OPEN : CLOSED;
        row.setAttribute('aria-expanded', String(open));
      };
      const activate = (fromTwisty) => {
        if (hasChildren && (fromTwisty || !node.target)) entry.open(below.hidden);
        else if (hasChildren) entry.open(true);
        if (node.target && !fromTwisty) onOpen(node.target);
      };
      twisty.addEventListener('click', (event) => { event.stopPropagation(); activate(true); });
      row.addEventListener('click', () => activate(false));
      row.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); activate(false); }
        else if (event.key === 'ArrowRight') entry.open(true);
        else if (event.key === 'ArrowLeft') entry.open(false);
      });
      rows.push(entry);
      add(into, row, below);
      if (node.open) entry.ensure();
    }
  }

  clear(container);
  add(container, h('div', { class: 'sh' }, title));
  const root = h('div', { role: 'tree', 'aria-label': title });
  build(nodes, 0, null, root);
  add(container, root);

  // The row for a target may not be built yet: look in the data, then open
  // the way down to it.
  function pathTo(list, target, trail) {
    for (const node of list) {
      if (sameTarget(node.target, target)) return [...trail, node];
      const found = pathTo(node.children, target, [...trail, node]);
      if (found) return found;
    }
    return null;
  }

  return function select(target) {
    if (selected) {
      selected.classList.remove('on');
      selected.removeAttribute('aria-selected');
    }
    selected = null;
    const path = target && pathTo(nodes, target, []);
    if (!path) return;
    for (const node of path.slice(0, -1)) {
      const entry = rows.find((candidate) => candidate.node === node);
      if (entry) entry.open(true);
    }
    const entry = rows.find((candidate) => candidate.node === path[path.length - 1]);
    if (!entry) return;
    selected = entry.row;
    selected.classList.add('on');
    selected.setAttribute('aria-selected', 'true');
    selected.scrollIntoView({ block: 'nearest' });
  };
}

// Every routine in the tree, for the command palette.
export function routinesOf(nodes, out = []) {
  for (const node of nodes) {
    if (node.target && node.target.type === 'routine' && node.kind === 'routine') out.push(node);
    routinesOf(node.children, out);
  }
  return out;
}

export function countRows(nodes) {
  return nodes.reduce((sum, node) => sum + 1 + countRows(node.children), 0);
}

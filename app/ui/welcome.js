// The first screen, the list of a folder's controller programs, and the
// empty comparison.

import { h, add, clear } from './dom.js';
import { call, HOST } from './api.js';
import { stillView } from './view.js';

// What the first screen says, here and on the browser's start card (shell.js).
export const HEADLINE = 'Open any controller program';
export const FORMATS = ['.ACD', '.L5X', 'TwinCAT 3', 'PLCopen XML', 'TIA project', 'TIA export'];
export const dropLines = () => ['Drop one file to view it', h('br'), 'or two to compare them'];

function when(seconds) {
  if (!seconds) return '';
  const date = new Date(seconds * 1000);
  if (date.toDateString() === new Date().toDateString()) return 'today';
  return date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
}

const link = (label, dim, run, title) => h('button', { type: 'button', class: 'lk', title, on: { click: run } },
  label, dim ? h('span', { class: 'dim' }, dim) : null);

export function welcomeView(app) {
  const view = { ...stillView('welcome', []), problem: null };
  const { el } = view;
  view.draw = () => {
    const recent = app.state.recent;
    clear(el);
    add(el, h('div', { class: 'wel' },
      view.problem ? h('div', { class: 'problem' }, view.problem) : null,
      h('h1', null, HEADLINE),
      h('div', { class: 'wg' },
        h('div', null,
          h('h3', null, 'Start'),
          link('Open a file…', null, () => app.openFile()),
          link('Compare two files…', null, () => app.compareFiles()),
          link('Open a folder…', null, () => app.openFolder()),
          h('button', { type: 'button', class: 'drop', on: { click: () => app.openFile() } }, dropLines()),
          h('div', null, FORMATS.map((format) => h('span', { class: 'chip' }, format)))),
        HOST.recent ? h('div', null,
          h('h3', null, 'Recent'),
          recent.length ? null : h('div', { class: 'dim' }, 'Nothing opened yet.'),
          recent.map((item, index) => link(item.name, [item.detail, when(item.opened)].filter(Boolean).join(' · '),
            () => app.openWith('open_recent', { index }), item.folder)),
          recent.length ? h('button', { type: 'button', class: 'lk dim', on: { click: () => app.clearRecent() } }, 'Clear this list') : null) : null)));
  };
  view.draw();
  return view;
}

export function listingView(app, listing) {
  const view = stillView('listing', [listing.folder]);
  view.count = () => ({ drawings: 0, lines: listing.files.length });
  // The listing leaves the page: the host lets go of it, unless something
  // was opened in its place and it has already.
  view.dispose = () => { call('close', { listing: listing.id }).catch(() => {}); };
  add(view.el, h('div', { class: 'wel' },
    h('h3', null, `Controller programs in ${listing.folder}`),
    listing.files.map((file, index) => link(file.name, file.format,
      () => app.openWith('open_listed', { listing: listing.id, index }))),
    listing.note ? h('div', { class: 'dim' }, listing.note) : null));
  return view;
}

export function noComparisonView(app) {
  const view = stillView('compare', []);
  add(view.el, h('div', { class: 'wel' },
    h('h1', null, 'Compare two files'),
    link('Choose the two files…', null, () => app.compareFiles()),
    h('button', { type: 'button', class: 'drop', on: { click: () => app.compareFiles() } }, 'Drop two files to compare them')));
  return view;
}

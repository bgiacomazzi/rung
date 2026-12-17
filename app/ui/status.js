// The status bar: what is open in a few words, how the labelling of its
// tags stands, and the controls that are there whatever is open.

import { $, h, add, clear, plural } from './dom.js';
import { chosen, THEMES } from './theme.js';
import { rolesOn, madeByModel, ROLES_STOPPED, NO_TAGS_READ } from './roles.js';

const MAC = /Mac/.test(navigator.platform);

// How soon a fact of the file leaves a bar that is too narrow for
// everything: the highest number first.
const LEAVES = { took: 9, summary: 9, tagsRead: 8, processor: 7, software: 6, readNote: 4, partial: 4, dated: 3 };

const fact = (leaves, el) => {
  el.dataset.leaves = leaves;
  return el;
};

export const tookText = (ms) => (ms == null ? null : ms < 1000 ? `Read in ${Math.max(1, Math.round(ms))} ms` : `Read in ${(ms / 1000).toFixed(1)} s`);

// A comparison in a few words: two files that were not compared or whose
// changes are held back have no count to show.
function comparisonStatus(comparison, listed) {
  if (comparison.relation === 'other_vendor') return 'Not compared';
  if (!listed) return 'Different programs';
  return comparison.identical ? 'Same logic' : plural(comparison.changes.length, 'change', 'changes');
}

// A bar too narrow for everything loses facts whole, one at a time, until
// the rest fits. The controls on the right stay; the name is shortened last.
export function fitStatus() {
  const bar = $('status');
  const name = bar.querySelector(':scope > .name');
  const facts = [...bar.querySelectorAll(':scope > [data-leaves]')].sort((a, b) => b.dataset.leaves - a.dataset.leaves);
  for (const item of facts) item.hidden = false;
  const tooNarrow = () => bar.scrollWidth > bar.clientWidth || (name && name.scrollWidth > name.clientWidth);
  for (const item of facts) {
    if (!tooNarrow()) break;
    item.hidden = true;
  }
}

// What the bar says of the open file. A host that measures the read
// (`timed`) also says what was read and how long it took.
function documentFacts(app, bar, timed) {
  const { doc, facts, took } = app.state;
  add(bar, h('span', { class: 'name' }, doc.fileName));
  if (facts && facts.headline) {
    add(bar, fact(LEAVES.dated, h('button', { type: 'button', on: { click: () => app.panel.show('file') } }, facts.headline)));
  }
  const said = [
    [LEAVES.software, doc.software || doc.format], [LEAVES.processor, doc.processor], [LEAVES.readNote, doc.readNote],
    [LEAVES.partial, doc.partial ? 'Part of a project' : null],
    [LEAVES.summary, timed ? doc.summary : null], [LEAVES.took, timed ? tookText(took) : null],
  ];
  for (const [leaves, text] of said) if (text) add(bar, fact(leaves, h('span', null, text)));
  if (doc.diagnostics.length) {
    add(bar, h('button', { type: 'button', on: { click: () => app.panel.show('problems') } }, `! ${doc.diagnostics.length} read best-effort`));
  }
}

// How the labelling of the open file's tags stands, while AI labels are on.
function labellingFacts(app, bar) {
  const { reading, stopped, nothingRead, protective, read } = app.labelling();
  const word = reading || (stopped && ROLES_STOPPED) || (nothingRead && NO_TAGS_READ);
  if (word) {
    add(bar, h('span', null, word));
  } else if (protective != null) {
    add(bar, h('span', null, h('button', { type: 'button', on: { click: () => app.setActivity('protection') } }, `${protective} protective`), ' ', madeByModel()));
    add(bar, fact(LEAVES.tagsRead, h('span', null, read)));
  }
}

// `timed`: the host measures how long a read takes (a browser does).
export function drawStatus(app, { timed, closable, version }) {
  const bar = clear($('status'));
  const { doc, comparison, listed, activity, busy, took } = app.state;
  if (closable && (doc || comparison)) {
    add(bar, h('button', { type: 'button', title: 'Close', 'aria-label': 'Close', on: { click: app.close } }, '✕'));
  }
  if (activity === 'compare' && comparison) {
    add(bar, h('span', { class: 'name' }, `${comparison.old.fileName} ↔ ${comparison.new.fileName}`));
    add(bar, h('span', null, comparisonStatus(comparison, listed)));
    if (timed) add(bar, fact(LEAVES.took, h('span', null, tookText(took))));
  } else if (doc) {
    documentFacts(app, bar, timed);
    if (rolesOn()) labellingFacts(app, bar);
  } else {
    add(bar, h('span', null, 'No file open'));
  }
  if (busy) add(bar, h('span', { class: 'busy' }, busy));
  add(bar, h('span', { class: 'g' }));
  add(bar, h('button', { type: 'button', on: { click: () => app.palette.open() } }, `Go to… ${MAC ? '⌘K' : 'Ctrl+K'}`));
  add(bar, h('button', { type: 'button', class: rolesOn() ? 'on' : null, 'aria-pressed': rolesOn() ? 'true' : 'false',
    on: { click: app.toggleRoles } }, 'AI labels'));
  const themes = h('span', { role: 'group', 'aria-label': 'Theme' }, 'Theme ');
  THEMES.forEach(([name, label], index) => {
    const on = name === chosen();
    if (index) add(themes, ' · ');
    add(themes, h('button', { type: 'button', class: on ? 'on' : null, 'aria-pressed': on ? 'true' : 'false', on: { click: () => app.chooseTheme(name) } }, label));
  });
  add(bar, themes);
  if (version) add(bar, h('span', null, version));
  fitStatus();
}

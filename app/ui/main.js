// The app's one page: the shell around what the Rust side reads and draws.

import { $, h, add, clear, pressed } from './dom.js';
import { call, listen, EVENTS, HOST } from './api.js';
import { initTheme, setTheme, THEMES } from './theme.js';
import { initSplit } from './split.js';
import { renderTree, routinesOf, sameTarget, countRows, BADGE_CLASS } from './tree.js';
import { routineView, tagsView } from './routine.js';
import { compareSide, compareView } from './compare.js';
import { welcomeView, listingView, noComparisonView } from './welcome.js';
import { createPanel } from './panel.js';
import { createPalette } from './palette.js';
import { initHover, subjectAt, cardFor, forgetCards } from './hover.js';
import { clock, paper, save } from './out.js';
import { initRoles, rolesOn, setRolesOn, protectionView, noProtectionView } from './roles.js';
import { drawStatus, fitStatus, tookText } from './status.js';
import { oneOf } from './prefs.js';

const MAX_TABS = 24;
const TOAST_MS = 6000;
// Script errors kept for the self-check's report, and how many of them it carries.
const MAX_ERRORS_KEPT = 50;
const MAX_ERRORS_REPORTED = 20;

// Two of the person's choices that are kept (prefs.js): how a changed rung
// is laid out, and which of a file's two views they last turned to.
const keptLayout = oneOf('layout', ['side', 'inPlace'], 'side');
const FILE_VIEWS = ['explorer', 'protection'];
const keptView = oneOf('view', FILE_VIEWS, 'explorer');

const state = {
  doc: null,          // the open file (DocumentView)
  comparison: null,   // the open comparison (CompareView)
  listed: false,      // whether the changes of the open comparison are listed
  facts: null,        // the file facts of the open file (Facts)
  sideFacts: null,    // the file facts of the two compared files, old then new
  recent: [],
  version: '',
  activity: 'explorer',                               // or 'compare', 'protection'
  tabs: [],                                           // { key, group, title, badge, view, closable, target }
  active: { explorer: 'welcome', compare: 'compare', protection: 'protection' },
  inPlace: keptLayout.get() === 'inPlace',            // layout of changed rungs: in place, or side by side
  took: null,         // how long the last read took, in milliseconds, from a host that times it
  busy: null,
  errors: [],
};

// What the views and the parts of the shell are given: the state, and what
// they may ask of the page. The bottom panel is `app.panel`, the command
// palette `app.palette`.
const app = { state };
// What a browser has around the page and the desktop's window does not: a
// start card while nothing is open, and the tab's own title.
const shell = HOST.browser ? HOST.browser(app) : null;
const sides = { explorer: h('div'), compare: h('div'), protection: h('div') };
// Marks the row of the tree that is open; set when a file's tree is drawn.
let selectInTree = () => {};

// ---------------------------------------------------------------- tabs

const groupTabs = () => state.tabs.filter((tab) => tab.group === state.activity);
const activeTab = () => state.tabs.find((tab) => tab.group === state.activity && tab.key === state.active[state.activity]);

function addTab(tab) {
  state.tabs.push(tab);
  add($('ed'), tab.view.el);
  tab.view.el.hidden = true;
  return tab;
}

function removeTab(tab) {
  const group = state.tabs.filter((other) => other.group === tab.group);
  const index = group.indexOf(tab);
  if (index < 0) return;
  state.tabs.splice(state.tabs.indexOf(tab), 1);
  tab.view.dispose();
  tab.view.el.remove();
  if (state.active[tab.group] === tab.key) {
    // The tab to its left takes over, or the first one.
    const rest = group.filter((other) => other !== tab);
    state.active[tab.group] = rest.length ? rest[Math.max(0, index - 1)].key : null;
  }
}

function activate(tab) {
  state.activity = tab.group;
  state.active[tab.group] = tab.key;
  render();
}

function closeTab(tab) {
  removeTab(tab);
  render();
}

// Keeps the number of open tabs bounded: the oldest that is not showing goes.
function trimTabs() {
  const closable = state.tabs.filter((tab) => tab.closable && tab.key !== state.active[tab.group]);
  while (state.tabs.length > MAX_TABS && closable.length) removeTab(closable.shift());
}

// ---------------------------------------------------------------- drawing the shell

function renderTabs() {
  const strip = clear($('tabs'));
  const current = activeTab();
  for (const tab of groupTabs()) {
    const on = tab === current;
    const el = h('div', { class: 'tab' + (on ? ' on' : ''), role: 'tab', 'aria-selected': on ? 'true' : 'false', title: tab.title, ...pressed(() => activate(tab)) },
      tab.badge ? h('span', { class: 'ic ' + (tab.badgeClass || '') }, tab.badge) : null,
      tab.title,
      tab.closable ? h('button', { type: 'button', class: 'x', title: 'Close', 'aria-label': `Close ${tab.title}`,
        on: { click: (event) => { event.stopPropagation(); closeTab(tab); }, keydown: (event) => { if (event.key === 'Enter') event.stopPropagation(); } } }, '✕') : h('span', { class: 'nox' }));
    // The middle button closes a tab, as in a browser.
    el.addEventListener('auxclick', (event) => { if (event.button === 1 && tab.closable) closeTab(tab); });
    add(strip, el);
  }
  // A row with more tabs than fit scrolls: the one that is open is in sight.
  const open = strip.querySelector('.tab.on');
  if (open) open.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}

function renderEditor() {
  const current = activeTab();
  for (const tab of state.tabs) tab.view.el.hidden = tab !== current;
  const crumb = clear($('crumb'));
  const parts = (current && current.view.crumbs) || [];
  parts.forEach((part, index) => {
    if (index) add(crumb, '›');
    add(crumb, index === parts.length - 1 ? h('b', null, part) : h('span', null, part));
  });
  selectInTree(state.activity === 'explorer' && current ? current.target : null);
}

function renderSide() {
  for (const [name, side] of Object.entries(sides)) side.hidden = state.activity !== name;
  for (const button of $('act').querySelectorAll('button')) {
    const on = button.dataset.act === state.activity;
    button.classList.toggle('on', on);
    // Search opens the panel or the palette; it is not a view to be in.
    if (button.dataset.act !== 'search') button.setAttribute('aria-pressed', on ? 'true' : 'false');
  }
}

function renderStatus() {
  // In a browser the version is part of the start card, and Close is in the bar.
  drawStatus(app, { timed: !!shell, closable: !!shell, version: shell ? null : `Rung ${state.version}` });
  renderShell();
}

const anythingOpen = () => !!(state.doc || state.comparison || state.tabs.some((tab) => tab.key === 'listing'));

// The status bar is redrawn on every change the shell shows, so it is drawn with it.
function renderShell() {
  if (!shell) return;
  const comparing = state.activity === 'compare' && state.comparison;
  shell.show({
    open: anythingOpen(),
    title: comparing ? `${state.comparison.old.fileName} ↔ ${state.comparison.new.fileName}` : state.doc ? state.doc.fileName : null,
    busy: state.busy,
    version: state.version,
  });
}

// What was just read, as a host that measures it says so on opening.
function receipt(doc, facts) {
  return [doc.fileName, [doc.format, doc.software].filter(Boolean).join(' · '), facts && facts.headline, doc.summary, tookText(state.took)]
    .filter(Boolean).join('\n');
}

function render() {
  renderSide();
  renderTabs();
  renderEditor();
  renderStatus();
}

// A view has learned its own heading: its tab and the path above it follow.
app.viewChanged = (view) => {
  const tab = state.tabs.find((candidate) => candidate.view === view);
  if (!tab) return;
  if (view.heading) {
    tab.title = view.heading.name;
    tab.badge = view.heading.badge;
    tab.badgeClass = BADGE_CLASS[view.heading.badge] || '';
  }
  renderTabs();
  renderEditor();
};

// ---------------------------------------------------------------- messages

let toastTimer = null;
function toast(text, bad) {
  const el = $('toast');
  el.textContent = text;
  el.classList.toggle('bad', !!bad);
  el.classList.add('on');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('on'), bad ? TOAST_MS * 2 : TOAST_MS);
}

app.toast = toast;
app.fail = (problem) => toast(String(problem), true);

function setBusy(text) {
  state.busy = text;
  renderStatus();
}
app.setBusy = setBusy;

// ---------------------------------------------------------------- opening things

function treeLabel(target) {
  const walk = (nodes) => {
    for (const node of nodes) {
      if (sameTarget(node.target, target)) return node;
      const found = walk(node.children);
      if (found) return found;
    }
    return null;
  };
  return state.doc ? walk(state.doc.tree) : null;
}

function openView(key, target, make) {
  let tab = state.tabs.find((candidate) => candidate.group === 'explorer' && candidate.key === key);
  if (!tab) {
    const node = treeLabel(target);
    tab = addTab({
      key, group: 'explorer', closable: true, target,
      title: node ? node.label : '…',
      badge: node ? node.badge : null,
      badgeClass: node && node.badge ? BADGE_CLASS[node.badge] || '' : '',
      view: make(),
    });
    if (app.panel.xref) tab.view.markHits(app.panel.xref.operands);
    trimTabs();
  }
  activate(tab);
  return tab;
}

// Follows a target from the tree, a cross-reference row, a search result or
// a diagnostic.
app.openTarget = (target) => {
  const doc = state.doc;
  if (!doc || !target) return Promise.resolve();
  if (target.type === 'tags') {
    const tab = openView('tags:' + JSON.stringify(target.scope), target, () => tagsView(app, doc, target.scope));
    return tab.view.ready;
  }
  const tab = openView('routine:' + target.routine, { type: 'routine', routine: target.routine },
    () => routineView(app, doc, target.routine));
  return tab.view.jump(target.position);
};

const protection = () => state.tabs.find((tab) => tab.group === 'protection');

// The protection tab is always there: for the open file, or saying there is none.
function setProtection(view) {
  const old = protection();
  if (old) removeTab(old);
  addTab({ key: 'protection', group: 'protection', closable: false, title: 'Protection', view });
  state.active.protection = 'protection';
}

// How the labelling of the open file's tags stands, for the status bar.
app.labelling = () => protection().view.labelling();

// More of a file's tags are labelled, or all of them: its routines take
// the marks there are so far, and the hover cards asked for before then are
// asked for again.
app.rolesChanged = (doc) => {
  if (!state.doc || state.doc.id !== doc) return;
  forgetCards();
  for (const tab of state.tabs) if (tab.view.loadRoles) tab.view.loadRoles();
  renderStatus();
};
// The count of tags read so far has moved, and nothing else.
app.rolesCounted = (doc) => { if (state.doc && state.doc.id === doc) renderStatus(); };

// Nothing is open: the page as it starts, and as it is again after Close.
function showNothing() {
  for (const tab of state.tabs.filter((candidate) => candidate.closable || candidate.group === 'compare')) removeTab(tab);
  state.doc = null;
  state.comparison = null;
  state.listed = false;
  state.facts = null;
  state.sideFacts = null;
  state.took = null;
  addTab({ key: 'compare', group: 'compare', closable: false, title: 'Compare', view: noComparisonView(app) });
  setProtection(noProtectionView(app));
  add(clear(sides.protection), h('div', { class: 'sh' }, 'Protection'));
  add(clear(sides.explorer), h('div', { class: 'sh' }, 'Explorer'),
    h('div', { class: 'side-note' }, 'No file open.', h('br'),
      h('button', { type: 'button', class: 'btn pri', on: { click: () => app.openFile() } }, 'Open a file')));
  add(clear(sides.compare), h('div', { class: 'sh' }, 'Compare'),
    h('div', { class: 'side-note' }, 'No comparison open.', h('br'),
      h('button', { type: 'button', class: 'btn pri', on: { click: () => app.compareFiles() } }, 'Compare two files')));
  selectInTree = () => {};
  forgetCards();
  // The panel is about what was open: it goes with it.
  app.panel.reset();
  app.panel.hide();
  state.activity = 'explorer';
  state.active = { explorer: 'welcome', compare: 'compare', protection: 'protection' };
}

function showDocument(doc) {
  for (const tab of state.tabs.filter((candidate) => candidate.group === 'explorer' && candidate.closable)) removeTab(tab);
  state.doc = doc;
  state.facts = null;
  setProtection(protectionView(app, doc, sides.protection));
  forgetCards();
  app.panel.reset();
  selectInTree = renderTree(sides.explorer, doc.treeTitle, doc.tree, app.openTarget);
  state.active.explorer = 'welcome';
  if (doc.first != null) app.openTarget({ type: 'routine', routine: doc.first });
  // A file opens in the explorer, or in the protection view for someone
  // who last turned to that.
  state.activity = keptView.get();
  render();
  if (doc.diagnostics.some((item) => item.severity !== 'info')) app.panel.show('problems');
  else if (app.panel.isOpen()) app.panel.show();
}

// Asks for the file facts of what was just opened and shows them where
// they belong. An answer for something closed meanwhile is dropped.
function loadFacts(doc) {
  return call('facts', { doc: doc.id, clock: clock() }).then((facts) => {
    if (state.doc !== doc) return null;
    state.facts = facts;
    renderStatus();
    app.panel.changed('file');
    return facts;
  }, () => null);
}

function loadSideFacts(comparison, view) {
  return call('compare_facts', { comparison: comparison.id, clock: clock() }).then((facts) => {
    if (state.comparison !== comparison) return;
    state.sideFacts = facts;
    view.setFacts(facts);
    app.panel.changed('file');
  }, () => {});
}

// Two different programs are named as such, and their changes are listed
// only when asked for.
function showComparison(comparison, listed = comparison.comparable) {
  state.comparison = comparison;
  state.listed = listed;
  state.sideFacts = null;
  const old = state.tabs.find((tab) => tab.group === 'compare');
  if (old) removeTab(old);
  // The changes of two different programs are sent only when asked for.
  const listAnyway = () => call('compare_anyway', { comparison: comparison.id }).then((all) => { if (state.comparison === comparison) showComparison(all, true); }, () => {});
  const view = compareView(app, comparison, listed, listAnyway);
  const title = `${comparison.old.fileName} ↔ ${comparison.new.fileName}`;
  addTab({ key: 'compare', group: 'compare', closable: false, title, view });
  compareSide(sides.compare, comparison, listed, (index) => view.pick(index));
  state.activity = 'compare';
  state.active.compare = 'compare';
  render();
  loadSideFacts(comparison, view);
}

function showListing(listing) {
  const old = state.tabs.find((tab) => tab.key === 'listing');
  if (old) removeTab(old);
  activate(addTab({ key: 'listing', group: 'explorer', closable: true, title: listing.folder, view: listingView(app, listing) }));
}

function refreshRecent() {
  if (!HOST.recent) return Promise.resolve();
  return call('recent').then((recent) => {
    state.recent = recent;
    welcome.draw();
  }, () => {});
}

function applyOpened(opened) {
  if (!opened || opened.kind === 'cancelled') return;
  welcome.problem = null;
  state.took = opened.took == null ? null : opened.took;
  if (opened.kind === 'document') {
    showDocument(opened.document);
    const facts = loadFacts(opened.document);
    if (shell) facts.then((known) => { if (state.doc === opened.document) toast(receipt(opened.document, known)); });
  }
  else if (opened.kind === 'comparison') showComparison(opened.comparison);
  else if (opened.kind === 'listing') showListing(opened.listing);
  refreshRecent();
}

// Runs a command that opens something, and shows what it gives.
app.openWith = async (command, args) => {
  try {
    applyOpened(await call(command, args));
  } catch (problem) {
    app.fail(problem);
    refreshRecent();
  } finally {
    setBusy(null);
  }
};
app.openFile = () => app.openWith('open_file');
app.openFolder = () => app.openWith('open_folder');
app.compareFiles = () => app.openWith('compare_files');
app.swapSides = () => state.comparison && app.openWith('swap_sides', { comparison: state.comparison.id });
// Closes everything on the page, and has the host let go of it.
app.close = () => {
  showNothing();
  render();
  call('close').catch(() => {});
};
app.toggleRoles = () => {
  setRolesOn(!rolesOn());
  renderStatus();
};
app.chooseTheme = (name) => {
  setTheme(name);
  renderStatus();
};
// The person chose the other layout for changed rungs.
app.setInPlace = (inPlace) => {
  state.inPlace = inPlace;
  keptLayout.set(inPlace ? 'inPlace' : 'side');
};
app.clearRecent = () => call('clear_recent').then((recent) => { state.recent = recent; welcome.draw(); }, app.fail);

app.saveHtml = () => {
  const what = state.activity === 'compare' && state.comparison
    ? { kind: 'comparison', id: state.comparison.id, inPlace: state.inPlace, anyway: state.listed }
    : state.doc ? { kind: 'document', id: state.doc.id } : null;
  if (!what) return toast('Open a file first.');
  return save(app, what);
};
app.saveReport = () => state.comparison && save(app, { kind: 'report', id: state.comparison.id, inPlace: state.inPlace, anyway: state.listed, paper: paper() });
app.saveTable = (table, format) => state.doc && save(app, { kind: 'table', id: state.doc.id, table, format });
app.saveProgram = () => state.doc && save(app, { kind: 'program', id: state.doc.id, uses: false, paper: paper() });

// Prints the view on screen through the system's print dialog, once all
// of it is on the page.
app.print = async () => {
  const tab = activeTab();
  if (!tab) return;
  try {
    setBusy('Preparing to print');
    await tab.view.drawn();
    if (tab.view.whole) await tab.view.whole();
    setBusy(null);
    await call('print_page');
  } catch (problem) {
    setBusy(null);
    app.fail(problem);
  }
};

// ---------------------------------------------------------------- cross-reference

app.markHits = (operands) => {
  for (const tab of state.tabs) tab.view.markHits(operands);
};

// Lists every use of a tag in the bottom panel. `routine` is where the tag
// was clicked, so that a program's own tag is found before a controller tag
// of the same name.
app.showXref = async (tag, routine, jumpToFirst) => {
  const doc = state.doc;
  if (!doc) return;
  try {
    const xref = await call('xref', { doc: doc.id, routine: routine == null ? null : routine, tag });
    // The file was closed, or another opened, while the answer was on its way: it is about neither.
    if (state.doc !== doc) return;
    // A number or other literal on a rung is not a tag: nothing to list.
    if (!xref.name && !xref.container && !jumpToFirst && !app.panel.isOpen()) return;
    app.panel.setXref(xref);
    app.markHits(xref.operands);
    if (jumpToFirst && xref.rows.length && xref.rows[0].target) await app.openTarget(xref.rows[0].target);
  } catch (problem) {
    // A file that was closed meanwhile has nothing to say.
    if (state.doc === doc) app.fail(problem);
  }
};

document.addEventListener('click', (event) => {
  const subject = subjectAt(event.target);
  // Only in a routine of the open file; a comparison's drawings are for reading.
  if (!subject || subject.kind === 'help' || subject.routine == null) return;
  if (!state.doc || subject.doc !== state.doc.id) return;
  if (subject.kind === 'tag') app.showXref(subject.text, subject.routine);
  else cardFor(subject).then((card) => { if (card && card.routine) app.openTarget(card.routine); });
});

// ---------------------------------------------------------------- palette

app.routineItems = () => {
  const doc = state.doc;
  if (!doc) return [];
  return routinesOf(doc.tree).map((node) => ({
    label: node.label, right: `routine${node.note ? ' · ' + node.note : ''}`, run: () => app.openTarget(node.target),
  }));
};

app.commands = () => {
  const command = (label, run) => ({ label, right: 'command', run });
  const list = [
    command('Open a file…', app.openFile),
    command('Open a folder…', app.openFolder),
    command('Compare two files…', app.compareFiles),
    command('Show Welcome', () => activate(state.tabs[0])),
  ];
  if (state.doc || state.comparison) {
    list.push(command('Save as HTML…', app.saveHtml));
    list.push(command('Print…', app.print));
    list.push(command('Show file details', () => app.panel.show('file')));
  }
  if (anythingOpen()) list.push(command('Close', app.close));
  if (state.doc) {
    list.push(command('Show diagnostics', () => app.panel.show('problems')));
    list.push(command('Search this file', () => app.panel.show('search')));
    list.push(command('Show protection', () => setActivity('protection')));
    list.push(command('Save all routines as PDF…', app.saveProgram));
    list.push(command('Save tag list as Excel…', () => app.saveTable('tags', 'xlsx')));
    list.push(command('Save tag list as CSV…', () => app.saveTable('tags', 'csv')));
  }
  if (state.comparison) {
    list.push(command('Show the comparison', () => setActivity('compare')));
    list.push(command('Swap old and new', app.swapSides));
    list.push(command('Save report…', app.saveReport));
  }
  list.push(command(rolesOn() ? 'Hide AI labels' : 'Show AI labels', app.toggleRoles));
  for (const [name, label] of THEMES) list.push(command(`Theme: ${label}`, () => app.chooseTheme(name)));
  if (state.recent.length) list.push(command('Clear the list of recent files', app.clearRecent));
  return list;
};

// ---------------------------------------------------------------- start

// The person turned to a view with the activity bar or a command. Search
// is not a view: it opens in the panel, or as the palette when no file is open.
function setActivity(name) {
  if (name === 'search') {
    if (state.doc) app.panel.show('search');
    else app.palette.open();
    return;
  }
  state.activity = name;
  if (FILE_VIEWS.includes(name)) keptView.set(name);
  render();
}
app.setActivity = setActivity;

function report(view, steps) {
  const count = view ? view.count() : { drawings: 0, lines: 0 };
  return {
    view: view ? view.kind : 'none',
    treeRows: state.doc ? countRows(state.doc.tree) : 0,
    drawings: count.drawings,
    lines: count.lines,
    steps: steps || [],
    errors: state.errors.slice(0, MAX_ERRORS_REPORTED),
  };
}

const noteError = (text) => { if (state.errors.length < MAX_ERRORS_KEPT) state.errors.push(String(text)); };
window.addEventListener('error', (event) => noteError(event.message || 'error'));
window.addEventListener('resize', fitStatus);
window.addEventListener('unhandledrejection', (event) => noteError(event.reason));
document.addEventListener('securitypolicyviolation', (event) => noteError(`blocked by the content policy: ${event.violatedDirective} ${event.blockedURI}`));

initTheme();
initSplit($('split'));
initRoles();
add($('side'), sides.explorer, sides.compare, sides.protection);
app.panel = createPanel(app, $('panel'));
app.palette = createPalette(app);
initHover();
const welcome = welcomeView(app);
addTab({ key: 'welcome', group: 'explorer', closable: false, title: 'Welcome', view: welcome });
showNothing();
for (const button of $('act').querySelectorAll('button')) button.addEventListener('click', () => setActivity(button.dataset.act));
$('toast').addEventListener('click', () => $('toast').classList.remove('on'));
render();

document.addEventListener('keydown', (event) => {
  const mod = event.metaKey || event.ctrlKey;
  const key = event.key.toLowerCase();
  if (mod && key === 'k') { event.preventDefault(); app.palette.open(); }
  else if (mod && key === 'p') { event.preventDefault(); app.print(); }
  else if (mod && key === 'o') { event.preventDefault(); app.openFile(); }
  else if (event.key === 'Escape' && app.palette.isOpen()) app.palette.close();
});

listen(EVENTS.busy, (text) => setBusy(String(text)));
listen(EVENTS.drag, (over) => $('drop').classList.toggle('on', !!over));
listen(EVENTS.opened, (opened) => { setBusy(null); applyOpened(opened); });
listen(EVENTS.failed, (problem) => { setBusy(null); app.fail(problem); });

(async () => {
  let steps = [];
  try {
    const start = await call('start');
    state.version = start.version;
    state.recent = start.recent;
    welcome.problem = start.problem;
    welcome.draw();
    setBusy(null);
    applyOpened(start.opened);
    const tab = activeTab();
    if (tab) await tab.view.drawn();
    if (start.check) {
      const check = await import('./check.js');
      steps = await check.walk({ app, activeTab, choose: start.choose });
    }
  } catch (problem) {
    noteError(problem);
    app.fail(problem);
  }
  const tab = activeTab();
  call('page_ready', { drawn: report(tab && tab.view, steps) }).catch(() => {});
})();

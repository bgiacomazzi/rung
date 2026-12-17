// Tag roles: the tags a small model inside the app points out as protecting
// or stopping equipment.
//
// What the model points out is a suggestion and is always shown as one.
// Every such mark on the page is built here: `roleChip` puts the kind and
// the AI badge on a tag, and a count or a list that rests on the model
// carries one badge. A tag the model does not point out gets nothing. The
// marks are never part of the file and never drawn as if they were.
//
// Each kind has a colour. The kinds' names come with the answers
// (`label` on a mark, `kinds` on the answer of `roles`); none is written here.

import { h, add, clear, pressed } from './dom.js';
import { stillView } from './view.js';
import { call } from './api.js';
import { tableButtons } from './out.js';
import { onOrOff } from './prefs.js';

// What is said of a file whose tags the model did not get through, and of
// one that has no tag the model reads.
export const ROLES_STOPPED = 'AI labels stopped';
export const NO_TAGS_READ = 'No tags read';

// The mark of the model: a sparkle, a four-point star with two small ones
// beside it, in the colour of the text around it. It is drawn once, in
// index.html (`#spark`), and copied here. The letters it replaced are still
// in the mark and are shown in its place when the body does not carry
// `spark` (index.html). It stands in a kind's pill, and beside a count or a
// list that rests on the model.
export function madeByModel() {
  const drawn = document.getElementById('spark');
  return h('span', { class: 'ai', role: 'img', 'aria-label': 'AI' },
    drawn ? drawn.content.firstElementChild.cloneNode(true) : null, h('span', null, 'AI'));
}

// A kind with its badge. `mark` is { kind, label }.
export function roleChip(mark) {
  return h('span', { class: 'rc rc-' + mark.kind }, mark.label, madeByModel());
}

// A tag with its kind: the line under a rung, the head of a change.
export function taggedRole(mark) {
  return h('span', { class: 'rt' }, h('span', { class: 'mono' }, mark.tag), roleChip(mark));
}

// The line a tag's hover card carries when the tag is pointed out.
export function roleLine(mark) {
  return h('div', { class: 'rl' }, roleChip(mark));
}

// ---------------------------------------------------------------- on or off

// Whether the marks show: on until the person turns them off, and kept
// (prefs.js). Off, the marks stay on the page and the style sheet hides
// them (`roles-off` on the body).
const kept = onOrOff('roles', true);

export const rolesOn = () => kept.get();

const apply = () => document.body.classList.toggle('roles-off', !rolesOn());

export function setRolesOn(on) {
  kept.set(on);
  apply();
}

export const initRoles = apply;

// ---------------------------------------------------------------- on the rung

function unmark(el) {
  for (const name of [...el.classList]) if (name.startsWith('rl-')) el.classList.remove(name);
}

// Puts the marks on the drawn rungs under `root`: a tag the model points
// out is tinted in the drawing and listed under its rung with its kind.
// `marks` maps a tag as the drawing writes it, in lower case, to its mark;
// without it every tint and list is taken away.
export function markRungs(root, marks) {
  for (const row of root.querySelectorAll('.rung')) {
    const old = row.querySelector('.rs');
    if (old) old.remove();
    const found = new Map();
    for (const label of row.querySelectorAll('.rung-svg [data-tag]')) {
      const instruction = label.closest('.rg-el');
      unmark(label);
      if (instruction) unmark(instruction);
      const key = label.dataset.tag.toLowerCase();
      const mark = marks && marks.get(key);
      if (!mark) continue;
      found.set(key, mark);
      label.classList.add('rl-' + mark.kind);
      // A contact or coil takes its tag's colour; a box with several tags does not.
      if (instruction && instruction.querySelectorAll('[data-tag]').length === 1) instruction.classList.add('rl-' + mark.kind);
    }
    if (found.size) add(row, h('div', { class: 'rs' }, [...found.values()].map(taggedRole)));
  }
}

export function marksByTag(marks) {
  return marks.length ? new Map(marks.map((mark) => [mark.tag.toLowerCase(), mark])) : null;
}

// ---------------------------------------------------------------- the protection view

// What the status bar says of the labelling of the open file: `reading`
// while tags are being read, with how far; then `stopped`, `nothingRead`,
// or `protective`, the count of tags pointed out, with `read`, how many
// tags the model read. All empty when no file is open.
const NO_LABELLING = { reading: null, stopped: false, nothingRead: false, protective: null, read: null };

export function noProtectionView(app) {
  const view = { ...stillView('protection', []), labelling: () => NO_LABELLING };
  add(view.el, h('div', { class: 'wel' },
    h('h1', null, 'Protection'),
    h('button', { type: 'button', class: 'lk', on: { click: () => app.openFile() } }, 'Open a file…')));
  return view;
}

// The tags of the open file that the model points out. `view.roles` is the
// last answer of the `roles` command. `view.filter` is the kind listed, or
// nothing for every kind. While the tags are still being labelled the view
// asks again, and the Rust side holds each answer back a moment, so no
// timer runs here. Each answer holds the tags pointed out so far: they are
// listed as they come, under a count of the tags read, and the app is told
// of each new batch and when the tags are done.
export function protectionView(app, doc, side) {
  const view = { ...stillView('protection', [doc.fileName, 'Protection'], { class: 'view sel', data: { doc: doc.id } }), roles: null, filter: null };
  const { el } = view;
  let gone = false;

  const total = (roles) => roles.kinds.reduce((sum, kind) => sum + kind.count, 0);
  const count = (roles, key) => roles.kinds.find((kind) => kind.kind === key).count;

  function drawSide() {
    clear(side);
    const roles = view.roles;
    const ready = !!roles && roles.state === 'ready';
    add(side, h('div', { class: 'sh' }, 'Protection', ready ? ' ' : null, ready ? madeByModel() : null));
    if (!ready || !roles.labelled) return;
    const item = (kind, label, count, sub) => h('div', {
      class: 'it' + (sub ? ' sub' : '') + (view.filter === kind ? ' on' : ''), role: 'button', ...pressed(() => view.setFilter(kind)),
    }, h('span', { class: 'dot rd-' + (kind || 'trip') }), h('span', { class: 'lb' }, label), h('span', { class: 'r' }, count));
    add(side, item(null, 'Protective', total(roles), false), roles.kinds.map((kind) => item(kind.kind, kind.heading, kind.count, true)));
  }

  function table(rows) {
    return h('table', { class: 'tbl' },
      h('thead', null, h('tr', null, ['Tag', 'Kind', 'Data type', 'Declared in', 'Uses', 'Description'].map((title) => h('th', null, title)))),
      h('tbody', null, rows.map((row) => h('tr', { class: 'row', ...pressed(() => app.showXref(row.reference, null, true)) },
        h('td', { class: 'mono' }, row.name), h('td', null, roleChip(row)),
        h('td', { class: 'mono' }, row.dataType), h('td', null, row.scope), h('td', null, row.uses),
        h('td', { class: 'wrap' }, row.description)))));
  }

  const reading = (roles) => (roles.total ? `Reading tags: ${roles.done} of ${roles.total}` : 'Reading tags');
  // How many of the file's tags the model read. It reads a tag when its
  // reader finds the tag used in logic, which in some kinds of file is few
  // of them: the two counts stand beside whatever was pointed out.
  const read = (roles) => `${roles.labelled} of ${roles.declared} tags read`;

  function draw() {
    clear(el);
    drawSide();
    const roles = view.roles;
    if (!roles) return;
    if (roles.state === 'none' || roles.state === 'stopped') {
      add(el, h('div', { class: 'dim' }, roles.state === 'none' ? 'No model in this build.' : `${ROLES_STOPPED}.`));
      return;
    }
    if (roles.state === 'ready' && !roles.labelled) {
      add(el, h('div', { class: 'dim' }, `${NO_TAGS_READ}.`));
      return;
    }
    const working = roles.state === 'working';
    if (working) add(el, h('div', { class: 'dim reading' }, reading(roles)));
    if (working && !roles.rows.length) return;
    add(el, h('div', { class: 'kpis' }, roles.kinds.map(({ kind, heading, count: tags }) => h('button', {
      type: 'button', class: 'kpi' + (view.filter === kind ? ' on' : ''), on: { click: () => view.setFilter(view.filter === kind ? null : kind) },
    }, h('b', { class: 'rn-' + kind }, tags), h('span', null, heading)))));
    if (!working) add(el, h('div', { class: 'dim tags-read' }, read(roles)));
    if (roles.note) add(el, h('div', { class: 'notice' }, roles.note));
    // The whole list is saved, whatever kind is on screen, once it is whole.
    if (!working && roles.rows.length) add(el, h('div', { class: 'bar out' }, h('span', { class: 'g' }), tableButtons(app, doc.id, 'protection')));
    const rows = roles.rows.filter((row) => !view.filter || row.kind === view.filter);
    if (rows.length) add(el, table(rows));
    else add(el, h('div', { class: 'dim' }, 'None'));
    const more = (view.filter ? count(roles, view.filter) : total(roles)) - rows.length;
    if (more > 0) add(el, h('div', { class: 'more' }, `${more} more`));
  }

  view.setFilter = (kind) => {
    view.filter = kind;
    draw();
    app.setActivity('protection');
  };

  // Asks until the tags are labelled, or it is known that they will not be.
  // `first()` is called when the first answer is drawn.
  async function follow(first) {
    try {
      for (let wait = false; !gone; wait = true) {
        const roles = await call('roles', { doc: doc.id, wait });
        if (gone) return;
        // An answer with no new tag changes the count and nothing else.
        const line = el.querySelector('.reading');
        const same = line && view.roles && roles.state === 'working' && roles.rows.length + roles.more === view.roles.rows.length + view.roles.more;
        view.roles = roles;
        if (same) line.textContent = reading(roles);
        else draw();
        first();
        if (same) app.rolesCounted(doc.id);
        else app.rolesChanged(doc.id);
        if (roles.state !== 'working') return;
      }
    } catch { /* the file was closed */ } finally {
      first();
    }
  }
  let settled = null;
  view.ready = new Promise((resolve) => { settled = follow(resolve); });
  view.settled = () => settled;
  view.labelling = () => {
    const roles = view.roles;
    if (!roles) return NO_LABELLING;
    const ready = roles.state === 'ready';
    return {
      reading: roles.state === 'working' ? reading(roles) : null,
      stopped: roles.state === 'stopped',
      nothingRead: ready && !roles.labelled,
      protective: ready && roles.labelled ? total(roles) : null,
      read: ready ? read(roles) : null,
    };
  };
  view.count = () => ({ drawings: 0, lines: el.querySelectorAll('tbody tr').length });
  view.dispose = () => { gone = true; };
  view.drawn = () => view.ready;
  return view;
}

// Asks for something that rests on the labelling until it is done.
// `get()` gives an answer with a `state`, held back a moment by the Rust
// side while it is `working`. `each(answer)` gets every answer, which holds
// what is known so far; `done()` is called after the settled one.
export function whenRolesSettle(get, each, done) {
  let gone = false;
  const ask = () => get().then((answer) => {
    if (gone) return;
    each(answer);
    if (answer.state === 'working') ask();
    else done();
  }, () => {});
  ask();
  return () => { gone = true; };
}

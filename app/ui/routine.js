// A routine in the editor area, and a table of tags.
//
// A routine is asked for in pieces. Each piece has a placeholder of about
// the right height; when a placeholder comes near the visible part of the
// tab its rungs are fetched, already drawn by rung-render, and put in place.

import { h, add, clear, drawing, flash, numbered } from './dom.js';
import { call } from './api.js';
import { stillView } from './view.js';
import { markRungs, marksByTag } from './roles.js';
import { paper, save, tableButtons } from './out.js';

const RUNGS_PER_PIECE = 30;
const RUNG_HEIGHT = 96;      // a guess, until the rungs are there
const LINES_PER_PIECE = 400;
const LINE_HEIGHT = 20;      // pre.st .ln in app.css
const TAG_ROWS = 500;
// A member of a structure stands this far in from its parent, after the cell's own padding (app.css).
const TAG_CELL_PADDING = 12;
const TAG_INDENT = 16;
// How far outside the visible part of the tab a piece is fetched.
const FETCH_AHEAD = '800px 0px';

function textNetwork(network, number, words) {
  const heading = network.heading.length ? network.heading.join(' · ') : `${words.rung} ${number}`;
  const lines = h('pre', { class: 'st' }, network.lines.map((line, i) => numbered(i + 1, line)));
  return h('div', { class: 'net' },
    h('div', { class: 'nh' }, heading, h('span', { class: 'dim' }, network.notice)),
    network.comment ? h('div', { class: 'cm' }, network.comment) : null,
    lines,
    network.more ? h('div', { class: 'more' }, `${network.more} more lines are not shown.`) : null);
}

// The two ways a routine leaves the app on paper. `Save PDF` opens its
// options: whether each rung is followed by where its tags are
// used, and this routine or all of them. `Print` prints the view as it is.
function paperButtons(app, doc, id) {
  const uses = h('input', { type: 'checkbox' });
  const all = h('input', { type: 'checkbox' });
  const menu = h('details', { class: 'menu' });
  const go = () => {
    menu.open = false;
    save(app, all.checked
      ? { kind: 'program', id: doc.id, uses: uses.checked, paper: paper() }
      : { kind: 'routine', id: doc.id, routine: id, uses: uses.checked, paper: paper() });
  };
  add(menu, h('summary', { class: 'btn' }, 'Save PDF'), h('div', null,
    h('label', { class: 'opt' }, uses, 'Cross-references'),
    h('label', { class: 'opt' }, all, 'All routines'),
    h('button', { type: 'button', class: 'btn pri', on: { click: go } }, 'Save')));
  return [menu, h('button', { type: 'button', class: 'btn', on: { click: () => app.print() } }, 'Print')];
}

// A routine. `view.ready` resolves when its heading is on screen;
// `view.jump(position)` scrolls to a rung or line and flashes it.
export function routineView(app, doc, id) {
  const el = h('div', { class: 'view', tabindex: -1, data: { doc: doc.id, routine: id } });
  const view = { el, kind: 'routine', crumbs: null, heading: null, pieces: [], hits: null, marks: null };
  const linesBody = () => view.heading.body === 'text' || view.heading.body === 'opaque';
  const perPiece = () => (linesBody() ? LINES_PER_PIECE : RUNGS_PER_PIECE);

  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) if (entry.isIntersecting) loadPiece(Number(entry.target.dataset.piece));
  }, { root: el, rootMargin: FETCH_AHEAD });

  function fill(piece, content) {
    clear(piece.el);
    if (linesBody()) {
      const pre = h('pre', { class: 'st' });
      content.forEach((line, i) => {
        const row = numbered(piece.start + i + 1, line);
        row.dataset.position = piece.start + i;
        add(pre, row);
      });
      add(piece.el, pre);
    } else {
      for (const rung of content) {
        const row = h('div', { class: 'rung', data: { position: rung.position } });
        add(row, rung.svg ? drawing(rung.svg) : textNetwork(rung.text, rung.number, doc.words));
        add(piece.el, row);
      }
      piece.el.style.minHeight = '';
      applyHits(piece.el);
      markRungs(piece.el, view.marks);
    }
  }

  function loadPiece(index) {
    const piece = view.pieces[index];
    if (!piece) return Promise.resolve();
    if (!piece.loading) {
      const args = { doc: doc.id, routine: id, start: piece.start, count: piece.count };
      piece.loading = call(linesBody() ? 'lines' : 'rungs', args).then((content) => {
        observer.unobserve(piece.el);
        fill(piece, content);
      }, (problem) => {
        piece.loading = null;
        clear(piece.el).append(String(problem));
      });
    }
    return piece.loading;
  }

  function applyHits(root) {
    for (const label of root.querySelectorAll('[data-tag]')) {
      label.classList.toggle('hit', !!view.hits && view.hits.has(label.dataset.tag.toLowerCase()));
    }
  }

  // Marks every reference to the tag whose cross-reference is open.
  view.markHits = (operands) => {
    view.hits = operands && operands.length ? new Set(operands.map((operand) => operand.toLowerCase())) : null;
    applyHits(el);
  };

  // Asks for the roles of this routine's tags and puts them on its rungs.
  // While the file's tags are being labelled there are the ones found so
  // far; the app calls this again with each batch.
  view.loadRoles = () => call('routine_roles', { doc: doc.id, routine: id }).then((marks) => {
    view.marks = marksByTag(marks);
    markRungs(el, view.marks);
  }, () => {});

  view.jump = async (position) => {
    await view.ready;
    if (position == null || !view.pieces.length) return;
    const index = Math.min(Math.floor(position / perPiece()), view.pieces.length - 1);
    const find = () => el.querySelector(`[data-position="${Number(position)}"]`);
    await loadPiece(index);
    const first = find();
    if (first) first.scrollIntoView({ block: 'center' });
    // The pieces around it get their real height now; settle on the rung again.
    await Promise.all([loadPiece(index - 1), loadPiece(index + 1)]);
    const target = find();
    if (target) {
      target.scrollIntoView({ block: 'center' });
      flash(target);
    }
  };

  view.count = () => ({
    drawings: el.querySelectorAll('svg.rung-svg').length,
    lines: el.querySelectorAll('pre.st .ln').length,
  });

  // Resolves when every piece is on the page, as printing needs.
  view.whole = () => Promise.all(view.pieces.map((piece, index) => loadPiece(index)));

  // Resolves when the first piece is on screen.
  view.drawn = async () => {
    await view.ready;
    await loadPiece(0);
  };

  view.ready = call('routine', { doc: doc.id, routine: id }).then((heading) => {
    view.heading = heading;
    view.crumbs = heading.crumbs;
    const head = h('div', { class: 'routine-head' });
    add(head, h('div', { class: 'bar out' }, h('span', { class: 'g' }), paperButtons(app, doc, id)));
    if (heading.description) add(head, h('div', { class: 'desc sel' }, heading.description));
    if (heading.pendingEdits) {
      add(head, h('div', { class: 'notice' }, 'This routine has online edits that were not assembled when the file was saved.'));
    }
    if (heading.notice) add(head, h('div', { class: 'notice' }, heading.notice));
    if (heading.declaration.length) {
      add(head, h('pre', { class: 'st' }, heading.declaration.map((line, i) => numbered(i + 1, line))));
    }
    add(el, head);
    if (heading.body === 'empty') {
      add(el, h('div', { class: 'dim' }, 'This routine has no logic.'));
    }
    const size = perPiece();
    for (let start = 0; start < heading.count; start += size) {
      const count = Math.min(size, heading.count - start);
      const piece = { start, count, loading: null, el: h('div', { data: { piece: view.pieces.length } }) };
      if (linesBody()) piece.el.style.height = (count * LINE_HEIGHT) + 'px';
      else piece.el.style.minHeight = (count * RUNG_HEIGHT) + 'px';
      view.pieces.push(piece);
      add(el, piece.el);
      observer.observe(piece.el);
    }
    if (heading.body === 'rungs' && doc.convention === 'rockwell') add(el, h('div', { class: 'end' }, '(End)'));
    app.viewChanged(view);
    if (heading.body === 'rungs') view.loadRoles();
  }, (problem) => {
    add(el, h('div', { class: 'problem' }, String(problem)));
  });

  view.dispose = () => observer.disconnect();
  return view;
}

// A table of tags: controller tags, a program's, an Add-On Instruction's
// parameters, the members of a data type.
export function tagsView(app, doc, scope) {
  const view = stillView('tags', null, { class: 'view sel', data: { doc: doc.id } });
  const { el } = view;
  const body = h('tbody');
  const more = h('div', { class: 'more' });
  let loaded = 0;

  function addRows(table) {
    for (const row of table.rows) {
      const name = h('td', { class: 'mono' }, row.name);
      name.style.paddingLeft = (TAG_CELL_PADDING + row.depth * TAG_INDENT) + 'px';
      add(body, h('tr', null, name, h('td', { class: 'mono' }, row.dataType), h('td', null, row.usage),
        h('td', { class: 'mono' }, row.detail), h('td', { class: 'wrap' }, row.description)));
    }
    loaded += table.rows.length;
    clear(more);
    if (loaded < table.total) {
      add(more, `${loaded} of ${table.total} shown. `, h('button', {
        type: 'button', class: 'btn',
        on: { click: () => call('tags', { doc: doc.id, scope, start: loaded, count: TAG_ROWS }).then(addRows, app.fail) },
      }, 'Show more'));
    }
  }

  view.ready = call('tags', { doc: doc.id, scope, start: 0, count: TAG_ROWS }).then((table) => {
    view.crumbs = table.crumbs;
    add(el, h('div', { class: 'bar out' }, h('span', { class: 'g' }), h('span', { class: 'dim' }, 'Tag list'), tableButtons(app, doc.id, 'tags')));
    if (table.declaration.length) {
      add(el, h('pre', { class: 'st' }, table.declaration.map((line, i) => numbered(i + 1, line))));
    }
    if (table.total === 0 && !table.declaration.length) {
      add(el, h('div', { class: 'dim' }, 'Nothing is declared here.'));
    } else if (table.total > 0) {
      add(el, h('table', { class: 'tbl' },
        h('thead', null, h('tr', null, ['Name', 'Data type', 'Usage', '', 'Description'].map((title) => h('th', null, title)))),
        body), more);
      addRows(table);
    }
    app.viewChanged(view);
  }, (problem) => {
    add(el, h('div', { class: 'problem' }, String(problem)));
  });
  view.count = () => ({ drawings: 0, lines: body.childElementCount });
  view.drawn = () => view.ready;
  return view;
}

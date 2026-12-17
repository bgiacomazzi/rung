// The bottom panel: cross-reference, search, what the reader could not
// fully read, and the facts of the open file.

import { h, add, clear, plural, pressed } from './dom.js';
import { call } from './api.js';
import { factsTable } from './out.js';

const SEARCH_LIMIT = 200;
const SEARCH_DELAY_MS = 150;
const SEVERITY_SIGN = { error: '✕', warning: '!', info: 'i' };

export function createPanel(app, el) {
  const panel = { tab: 'xref', xref: null, query: '', hits: null };
  const tabs = {};
  const body = h('div', { class: 'pb' });
  const head = h('div', { class: 'ph', role: 'tablist' });
  for (const [name, label] of [['xref', 'Cross reference'], ['search', 'Search'], ['problems', 'Diagnostics'], ['file', 'File']]) {
    tabs[name] = h('button', { type: 'button', role: 'tab', on: { click: () => panel.show(name) } }, label);
    add(head, tabs[name]);
  }
  add(head, h('button', { type: 'button', class: 'x', title: 'Close', 'aria-label': 'Close panel', on: { click: () => panel.hide() } }, '✕'));
  add(el, head, body);

  // A row that leads somewhere: to `target`, or to whatever `run` does.
  const jumpRow = (cells, target, run) => (target || run
    ? h('tr', { class: 'row', ...pressed(() => (run ? run() : app.openTarget(target))) }, cells)
    : h('tr', null, cells));
  const header = (...titles) => h('thead', null, h('tr', null, titles.map((title) => h('th', null, title))));

  const useRows = (rows) => rows.map((row) => jumpRow([
    h('td', { class: 'mono' }, row.operand),
    h('td', null, row.owner && row.owner !== row.routine ? `${row.owner} › ${row.routine}` : row.routine),
    h('td', null, row.place),
    h('td', { class: 'mono' }, row.instruction),
    h('td', null, row.access.includes('writes') ? h('span', { class: 'pill warn' }, row.access) : row.access),
    h('td', { class: 'mono dim' }, row.context),
  ], row.target));
  // A call that connects something to a block parameter, as a row of the
  // same table: the caller writes an input and reads an output.
  const bindingRows = (bindings) => bindings.map((row) => jumpRow([
    h('td', { class: 'mono' }, row.text),
    h('td', null, row.owner && row.owner !== row.routine ? `${row.owner} › ${row.routine}` : row.routine),
    h('td', null, row.place),
    h('td', { class: 'mono' }, ''),
    h('td', null, row.word.startsWith('bound') ? h('span', { class: 'pill warn' }, row.word) : row.word),
    h('td', { class: 'mono dim' }, row.context),
  ], row.target));
  const useTable = (tag) => h('table', null, header('Reference', 'Routine', 'Location', 'Instruction', 'Use', ''),
    h('tbody', null, useRows(tag.rows), bindingRows(tag.bindings)));

  function drawXref() {
    const xref = panel.xref;
    if (!xref) {
      add(body, h('div', { class: 'lead' }, 'No tag chosen.'));
      return;
    }
    if (!xref.name && !xref.container) {
      add(body, h('div', { class: 'lead' }, h('b', null, xref.asked), ' is not used in anything that could be read.'));
    }
    if (xref.name) {
      const scopes = 1 + xref.also.length + xref.moreScopes;
      if (scopes > 1) {
        add(body, h('div', { class: 'lead' }, `${scopes} tags are named ${xref.name}. Each is listed with its own uses.`));
      }
      add(body, h('div', { class: 'lead sel' }, h('b', null, xref.name),
        [xref.dataType, xref.description, xref.scope, plural(xref.total, 'use', 'uses')].filter(Boolean).map((part) => ' · ' + part)));
      add(body, useTable(xref));
      if (xref.total > xref.rows.length) {
        add(body, h('div', { class: 'lead' }, `The first ${xref.rows.length} of ${xref.total} are listed.`));
      }
      for (const other of xref.also) {
        add(body, h('div', { class: 'lead sel' }, h('b', null, other.name),
          [other.dataType, other.scope, plural(other.total, 'use', 'uses')].filter(Boolean).map((part) => ' · ' + part)));
        add(body, useTable(other));
        if (other.total > other.rows.length) {
          add(body, h('div', { class: 'lead' }, `The first ${other.rows.length} of ${other.total} are listed.`));
        }
      }
      if (xref.moreScopes > 0) {
        add(body, h('div', { class: 'lead' }, `${plural(xref.moreScopes, 'more scope has', 'more scopes have')} a tag of this name. Open one from its own routine or tag table.`));
      }
    }
    const container = xref.container;
    if (container) {
      add(body, h('div', { class: 'lead sel' }, h('b', null, container.name),
        ` · ${container.kind} · ${plural(container.total, 'variable', 'variables')}`));
      add(body, h('table', null, header('Variable', 'Type', 'Uses'),
        h('tbody', null, container.members.map((member) => jumpRow([
          h('td', { class: 'mono' }, member.name),
          h('td', { class: 'mono' }, member.dataType),
          h('td', null, plural(member.uses, 'use', 'uses')),
        ], null, () => app.showXref(member.ask, null))))));
      if (container.total > container.members.length) {
        add(body, h('div', { class: 'lead' }, `The first ${container.members.length} of ${container.total} are listed.`));
      }
    }
    if (xref.unread) add(body, h('div', { class: 'lead' }, xref.unread));
  }

  let searchTimer = null;
  let searchToken = 0;
  const results = h('div');
  function drawHits() {
    clear(results);
    if (!panel.hits) return;
    if (!panel.hits.length) {
      add(results, h('div', { class: 'lead' }, 'Nothing found.'));
      return;
    }
    add(results, h('table', null, header('', 'Found', '', 'Where'),
      h('tbody', null, panel.hits.map((hit) => jumpRow([
        h('td', { class: 'dim' }, hit.kind),
        h('td', { class: 'mono' }, hit.text),
        h('td', { class: 'dim' }, hit.detail || ''),
        h('td', null, hit.place),
      ], hit.target, hit.tag ? () => app.showXref(hit.tag, null) : null)))));
  }
  function runSearch(query) {
    panel.query = query;
    clearTimeout(searchTimer);
    const doc = app.state.doc;
    if (!doc || !query.trim()) {
      panel.hits = null;
      drawHits();
      return Promise.resolve();
    }
    const token = ++searchToken;
    return new Promise((resolve) => {
      searchTimer = setTimeout(() => {
        call('search', { doc: doc.id, query, limit: SEARCH_LIMIT }).then((hits) => {
          if (token === searchToken) {
            panel.hits = hits;
            drawHits();
          }
        }, app.fail).then(resolve);
      }, SEARCH_DELAY_MS);
    });
  }
  panel.search = runSearch;

  function drawSearch() {
    if (!app.state.doc) {
      add(body, h('div', { class: 'lead' }, 'No file open.'));
      return;
    }
    const input = h('input', {
      type: 'text', value: panel.query, placeholder: 'Search tags, names, comments and logic',
      autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', 'aria-label': 'Search',
      on: { input: (event) => runSearch(event.target.value) },
    });
    add(body, input, results);
    drawHits();
    input.focus();
  }

  function drawProblems() {
    const doc = app.state.doc;
    if (!doc) {
      add(body, h('div', { class: 'lead' }, 'No file open.'));
      return;
    }
    if (!doc.diagnostics.length) {
      add(body, h('div', { class: 'lead' }, 'The reader reported nothing it could not read.'));
      return;
    }
    add(body, h('table', null, header('', 'Read best-effort or not read', 'Where', ''),
      h('tbody', null, doc.diagnostics.map((item) => jumpRow([
        h('td', null, h('span', { class: 'sev ' + item.severity, title: item.severity }, SEVERITY_SIGN[item.severity] || '')),
        h('td', { class: 'wrap sel' }, item.message),
        h('td', null, item.place),
        h('td', { class: 'mono dim' }, item.code),
      ], item.target)))));
  }

  // The facts of the open file, or of both files of the comparison on screen.
  function drawFile() {
    const { activity, comparison, sideFacts, facts } = app.state;
    const files = activity === 'compare' && comparison && sideFacts
      ? [{ title: 'Before', facts: sideFacts[0] }, { title: 'After', facts: sideFacts[1] }]
      : facts ? [{ title: '', facts }] : [];
    if (files.length) add(body, factsTable(files));
    else add(body, h('div', { class: 'lead' }, 'No file open.'));
  }

  function draw() {
    for (const [name, button] of Object.entries(tabs)) {
      button.classList.toggle('on', name === panel.tab);
      button.setAttribute('aria-selected', name === panel.tab ? 'true' : 'false');
    }
    const count = app.state.doc ? app.state.doc.diagnostics.length : 0;
    tabs.problems.textContent = count ? `Diagnostics ${count}` : 'Diagnostics';
    clear(body);
    ({ xref: drawXref, search: drawSearch, problems: drawProblems, file: drawFile })[panel.tab]();
  }

  panel.isOpen = () => el.classList.contains('on');
  panel.show = (tab) => {
    panel.tab = tab || panel.tab;
    el.classList.add('on');
    draw();
  };
  panel.hide = () => {
    el.classList.remove('on');
    if (panel.xref) {
      panel.xref = null;
      app.markHits(null);
    }
  };
  panel.setXref = (xref) => {
    panel.xref = xref;
    panel.show('xref');
  };
  // A new file: nothing shown is about it.
  panel.reset = () => {
    panel.xref = null;
    panel.hits = null;
    panel.query = '';
    clear(results);
    if (panel.isOpen()) draw();
  };
  // What a tab shows has changed: it is drawn again if it is the one open.
  panel.changed = (tab) => { if (panel.isOpen() && panel.tab === tab) draw(); };
  panel.rows = () => body.querySelectorAll('tr.row').length;
  return panel;
}

// What leaves the app as a file, and the file facts shown beside what is
// open. The Rust side makes every file; here are the buttons that ask for
// one, the paper their region prints on, and the clock times are shown on.

import { h, add } from './dom.js';
import { call } from './api.js';

// The reader's clock: now, and how far their zone is ahead of UTC.
export const clock = () => ({ nowMs: Date.now(), offsetMinutes: -new Date().getTimezoneOffset() });

// ---------------------------------------------------------------- paper

// Where US Letter is the paper in the printer.
const LETTER_REGIONS = new Set(['US', 'CA', 'MX', 'PH', 'CL', 'CO', 'VE', 'CR', 'PA', 'GT', 'DO', 'PR']);

// The paper the reader's region prints on. Nothing on the page asks: the
// command line has --paper for anyone who needs the other.
export function paper() {
  try {
    return LETTER_REGIONS.has(new Intl.Locale(navigator.language).maximize().region) ? 'letter' : 'a4';
  } catch {
    return 'a4';
  }
}

// ---------------------------------------------------------------- saving

// Asks for a file and has the host save it: through the system's dialog on
// the desktop, as a download in a browser. The host says when it starts
// making the file, which for a large one takes a while; the status bar
// shows that until the file is saved.
export async function save(app, what) {
  try {
    const name = await call('save', { what, clock: clock() });
    if (name) app.toast(`Saved ${name}`);
  } catch (problem) {
    app.fail(problem);
  } finally {
    app.setBusy(null);
  }
}

const TABLE_FORMATS = [['xlsx', 'Save as Excel'], ['csv', 'Save as CSV']];

// The two buttons that save a table of a file: `table` is `protection` or `tags`.
export function tableButtons(app, doc, table) {
  return TABLE_FORMATS.map(([format, label]) => h('button', {
    type: 'button', class: 'btn', on: { click: () => save(app, { kind: 'table', id: doc, table, format }) },
  }, label));
}

// ---------------------------------------------------------------- file facts

// A date among the facts says who says so: the file, the disk, the browser.
const dated = (facts) => facts.rows.filter((fact) => fact.origin);

// The dates of a file on one line, each with who says so.
export function datesLine(facts) {
  return dated(facts).map((fact) => h('span', { class: 'fact', title: fact.source || null },
    h('span', { class: 'dim' }, `${fact.label} (${fact.origin}) `), fact.value));
}

// Every fact of one file, or of two side by side: a row a fact, a column a file.
export function factsTable(files) {
  const labelOf = (fact) => (fact.origin ? `${fact.label} (${fact.origin})` : fact.label);
  const labels = [];
  for (const { facts } of files) {
    for (const fact of facts.rows) if (!labels.includes(labelOf(fact))) labels.push(labelOf(fact));
  }
  const cell = (facts, label) => {
    const found = facts.rows.filter((fact) => labelOf(fact) === label);
    return h('td', { class: 'sel', title: found.map((fact) => fact.source).filter(Boolean).join(', ') || null },
      found.map((fact, index) => [index ? h('br') : null, fact.value]));
  };
  const table = h('table', { class: 'facts' });
  if (files.length > 1) add(table, h('thead', null, h('tr', null, h('th'), files.map((file) => h('th', null, file.title)))));
  add(table, h('tbody', null, labels.map((label) => h('tr', null, h('td', { class: 'dim' }, label), files.map((file) => cell(file.facts, label))))));
  return table;
}

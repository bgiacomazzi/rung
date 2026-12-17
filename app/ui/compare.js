// Two files compared. The list of sentences in the side bar is the
// navigation; each change is drawn, by rung-render, when its card comes
// near the visible part of the tab.

import { h, add, clear, drawing, flash, plural, pressed } from './dom.js';
import { call } from './api.js';
import { datesLine } from './out.js';
import { taggedRole, madeByModel, whenRolesSettle } from './roles.js';

// How far outside the visible part of the tab a change is drawn.
const DRAW_AHEAD = '600px 0px';

function mark(row) {
  return h('span', { class: 'mk ' + row.kind, title: row.kind }, row.sign === '-' ? '−' : row.sign);
}

// The side bar: one row per change, then what was left out. Two different
// programs are named as such; their changes are listed when `listed` says so.
export function compareSide(container, comparison, listed, onPick) {
  clear(container);
  if (!listed) {
    add(container, h('div', { class: 'side-note' }, comparison.identity[0]));
    return;
  }
  add(container, h('div', { class: 'sh' }, plural(comparison.changes.length, 'change', 'changes')));
  if (!comparison.changes.length) {
    add(container, h('div', { class: 'side-note' }, comparison.summary));
  }
  for (const row of comparison.changes) {
    add(container, h('div', { class: 'sl', role: 'button', ...pressed(() => onPick(row.index)) },
      mark(row), h('span', null, row.sentence), h('div', { class: 'ex' }, row.place)));
  }
  if (comparison.leftOut.length) {
    add(container, h('div', { class: 'sh' }, 'Left out'),
      h('div', { class: 'side-note' }, comparison.leftOut.map((line) => h('div', null, line))));
  }
}

// `listed`: the changes are shown. `listAnyway` shows them when they are not.
export function compareView(app, comparison, listed, listAnyway) {
  const changes = listed ? comparison.changes : [];
  const el = h('div', { class: 'view', tabindex: -1, data: { doc: comparison.new.doc } });
  const view = {
    el, kind: 'compare',
    crumbs: [`${comparison.old.fileName} ↔ ${comparison.new.fileName}`],
    jump: async () => {}, markHits: () => {},
  };
  const cards = [];

  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) if (entry.isIntersecting) load(cards[Number(entry.target.dataset.index)]);
  }, { root: el, rootMargin: DRAW_AHEAD });

  function load(card) {
    if (!card || !card.body) return Promise.resolve();
    if (!card.loading) {
      const args = { comparison: comparison.id, index: card.row.index, inPlace: app.state.inPlace, anyway: listed };
      card.loading = call('change', args).then((detail) => {
        // The layout was switched while this was on its way: the card has
        // been asked for again and this answer is the old layout.
        if (args.inPlace !== app.state.inPlace) return;
        clear(card.body).classList.remove('wait');
        for (const svg of detail.svg) add(card.body, drawing(svg));
        if (detail.moreDrawings) {
          add(card.body, h('div', { class: 'dim' }, `${plural(detail.moreDrawings, 'more place is', 'more places are')} not drawn.`));
        }
        if (detail.lines.length) {
          add(card.body, h('pre', { class: 'st' }, detail.lines.map((line) => h('div', {
            class: 'ln' + (line.sign === '+' ? ' a' : line.sign === '-' ? ' d' : ''),
          }, h('span', { class: 'no' }, `${line.sign === '-' ? '−' : line.sign} ${line.number}`), line.text))));
        }
        if (detail.moreLines) add(card.body, h('div', { class: 'more' }, `${detail.moreLines} more lines are not shown.`));
      }, (problem) => {
        card.loading = null;
        clear(card.body).append(String(problem));
      });
    }
    return card.loading;
  }

  // Draws every card again in the other layout.
  function redraw() {
    for (const card of cards) {
      if (!card.body) continue;
      card.loading = null;
      observer.unobserve(card.el);
      observer.observe(card.el);
    }
  }

  const side = h('button', { type: 'button' }, 'Side by side');
  const inPlace = h('button', { type: 'button' }, 'In place');
  const setMode = (value) => {
    for (const [button, on] of [[side, !value], [inPlace, value]]) {
      button.classList.toggle('on', on);
      button.setAttribute('aria-pressed', on ? 'true' : 'false');
    }
    if (app.state.inPlace === value) return;
    app.setInPlace(value);
    redraw();
  };
  side.addEventListener('click', () => setMode(false));
  inPlace.addEventListener('click', () => setMode(true));
  view.setMode = setMode;
  setMode(app.state.inPlace);

  add(el, h('div', { class: 'bar' },
    h('div', { class: 'seg' }, side, inPlace),
    h('span', { class: 'g' }),
    h('button', { type: 'button', class: 'btn', on: { click: () => app.swapSides() } }, 'Swap old and new'),
    h('button', { type: 'button', class: 'btn pri', on: { click: () => app.saveReport() } }, 'Save report'),
    h('button', { type: 'button', class: 'btn', on: { click: () => app.saveHtml() } }, 'Save as HTML')));

  // Each file on a line of its own, and its dates on the line under it.
  const dates = [h('span', { class: 'dates sel' }), h('span', { class: 'dates sel' })];
  const facts = (label, sideView, dated) => [
    h('span', { class: 'k' }, label),
    h('span', { class: 'sel' }, [sideView.fileName, sideView.title, sideView.format].filter(Boolean).join(' · '),
      sideView.diagnostics ? h('span', { class: 'pill warn' }, `${sideView.diagnostics} read best-effort`) : null),
    h('span'), dated,
  ];
  add(el, h('div', { class: 'sides' }, facts('Before', comparison.old, dates[0]), facts('After', comparison.new, dates[1])));
  view.setFacts = (sideFacts) => sideFacts.forEach((side, index) => add(clear(dates[index]), datesLine(side)));
  // What the files are to each other and which is the older, then the counts.
  add(el, h('div', { class: 'verdict sel' }, comparison.identity.map((line) => h('div', null, line)),
    listed && comparison.summary ? h('div', { class: 'counts' }, comparison.summary) : null));
  if (comparison.note) add(el, h('div', { class: 'note sel' }, comparison.note));
  if (!listed && comparison.heldBack) {
    add(el, h('div', { class: 'note' },
      h('div', null, comparison.heldBack),
      h('button', { type: 'button', class: 'btn', on: { click: listAnyway } }, 'Compare anyway')));
  }
  const protective = h('div', { class: 'protline', hidden: true });
  add(el, protective);

  for (const row of changes) {
    const hasBody = row.drawings + row.lines > 0;
    const card = {
      row, loading: null,
      body: hasBody ? h('div', { class: 'dr wait' }, '…') : null,
      // Something removed is only in the older file; its hover cards come from there.
      el: h('div', { class: 'chg' + (hasBody ? ' body' : ''), data: {
        index: row.index, doc: row.kind === 'removed' ? comparison.old.doc : comparison.new.doc,
      } }),
    };
    const detail = [row.place, ...row.terms].filter(Boolean).join(' · ');
    add(card.el, h('div', { class: 'hd' }, mark(row),
      h('b', null, row.sentence, row.safety ? h('span', { class: 'pill warn' }, 'safety') : null),
      h('div', { class: 'ex' }, detail)), card.body);
    card.roles = h('div', { class: 'rs' });
    add(card.el.firstElementChild, card.roles);
    cards.push(card);
    add(el, card.el);
    if (hasBody) observer.observe(card.el);
  }

  // The changes that name a protective tag stand out: a line above the list
  // counts them, and each carries the tags and their kinds. Called again as
  // more tags are labelled, with the changes found so far.
  let marked = 0;
  function showRoles(roles) {
    const marks = roles.changes.reduce((sum, change) => sum + change.marks.length + change.more, 0);
    if (marks === marked) return;
    marked = marks;
    // The marks there are now are all the marks: a labelling that stopped
    // takes back the ones it had given.
    for (const card of cards) {
      card.el.classList.remove('prot');
      clear(card.roles);
    }
    protective.hidden = true;
    if (!marks) {
      el.classList.remove('prot-only');
      return;
    }
    for (const change of roles.changes) {
      const card = cards[change.index];
      if (!card) continue;
      card.el.classList.add('prot');
      add(clear(card.roles), change.marks.map(taggedRole), change.more ? h('span', { class: 'dim' }, `${change.more} more`) : null);
    }
    const narrowed = el.classList.contains('prot-only');
    const only = h('button', { type: 'button', class: 'btn' + (narrowed ? ' pri' : ''), 'aria-pressed': narrowed ? 'true' : 'false', on: { click: () => {
      const on = el.classList.toggle('prot-only');
      only.setAttribute('aria-pressed', on ? 'true' : 'false');
      only.classList.toggle('pri', on);
    } } }, 'Show only these');
    add(clear(protective), madeByModel(),
      h('b', null, `${roles.changes.length} of ${plural(cards.length, 'change touches', 'changes touch')} protective logic.`), only);
    protective.hidden = false;
  }
  let stopAsking = () => {};
  // Resolves when the roles are on the cards, or it is known there are none.
  view.rolesShown = !changes.length ? Promise.resolve() : new Promise((resolve) => {
    stopAsking = whenRolesSettle(() => call('compare_roles', { comparison: comparison.id, wait: true, anyway: listed }), showRoles, resolve);
  });

  // Scrolls to a change and flashes it.
  view.pick = async (index) => {
    const card = cards[index];
    if (!card) return;
    card.el.scrollIntoView({ block: 'start' });
    await load(card);
    card.el.scrollIntoView({ block: 'start' });
    flash(card.el);
  };
  // Resolves when every change is drawn, as printing needs.
  view.whole = () => Promise.all(cards.map(load));
  view.count = () => ({
    drawings: el.querySelectorAll('svg.rung-svg').length,
    lines: el.querySelectorAll('pre.st .ln').length,
  });
  view.drawn = () => load(cards.find((card) => card.body));
  view.ready = Promise.resolve();
  view.dispose = () => { observer.disconnect(); stopAsking(); };
  view.roleMarks = () => el.querySelectorAll('.chg.prot').length;
  return view;
}

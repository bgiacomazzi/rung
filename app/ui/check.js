// The self-check behind `rung-app --check <file> [<file>]`: after the first
// view is drawn, use the app the way a person would and say what happened.
// It is loaded only for that option. Each step adds one line to the report
// the app prints before it exits.

import { $ } from './dom.js';
import { chosen, setTheme, shown } from './theme.js';
import { rolesOn } from './roles.js';
import { subjectAt, cardFor, cardContent } from './hover.js';
import { routinesOf } from './tree.js';

const MAX_ROUTINES_TRIED = 8;

const allNodes = (nodes) => nodes.flatMap((node) => [node, ...allNodes(node.children)]);

// The pause in which a change drawn in the other layout arrives.
const REDRAW_MS = 400;

// How long the choices made at the end are given to reach the app, which
// exits when the report does.
const KEPT_MS = 300;

// `activeTab()` is the tab on screen. With `choose`, the walk ends by making
// three choices as the buttons make them, and leaves them made.
export async function walk({ app, activeTab, choose }) {
  const { state, panel, palette, setActivity } = app;
  const steps = [];
  const step = async (name, run) => {
    try {
      steps.push(`${name}: ${await run()}`);
    } catch (problem) {
      steps.push(`${name}: FAILED ${problem}`);
      state.errors.push(`${name}: ${problem}`);
    }
  };

  // What leaves the app: the buttons a person would press. None is pressed
  // here, since each opens the system's dialog.
  const outButtons = (el, bar = '.bar.out') => [...el.querySelectorAll(`${bar} .btn`)].map((button) => button.textContent.trim() || button.value).join(', ');
  // What the page started with of the person's choices, and the window it is in.
  await step('kept', async () => `theme=${chosen()} labels=${rolesOn() ? 'on' : 'off'} side=${$('split').getAttribute('aria-valuenow')} ` +
    `layout=${state.inPlace ? 'inPlace' : 'side'} view=${state.activity} window=${window.innerWidth}x${window.innerHeight}`);
  await step('themes', async () => {
    const before = chosen();
    const seen = [];
    for (const name of ['dark', 'light', 'hc', 'system']) {
      setTheme(name);
      seen.push(`${name}=${shown()}:${getComputedStyle(document.body).getPropertyValue('--bg').trim()}`);
    }
    setTheme(before);
    return seen.join(' ');
  });

  if (state.doc) {
    setActivity('explorer');
    let view = activeTab().view;
    const firstTag = () => view.el.querySelector('.rung-svg [data-tag]');
    await step('routine', async () => {
      const count = view.count();
      return `${view.heading ? view.heading.name : view.kind} drawings=${count.drawings} lines=${count.lines}`;
    });
    // The first routine may only call others; look on for one that names a tag.
    if (!firstTag()) {
      await step('next routine with a tag', async () => {
        for (const node of routinesOf(state.doc.tree).slice(0, MAX_ROUTINES_TRIED)) {
          await app.openTarget(node.target);
          view = activeTab().view;
          await view.drawn();
          if (firstTag()) return `${node.label} drawings=${view.count().drawings}`;
        }
        return 'none';
      });
    }
    const label = firstTag();
    const shownRoutine = view.heading ? view.heading.id : state.doc.first;
    if (label) {
      await step('rule from rung.css', async () => {
        const wire = view.el.querySelector('.rung-svg .rg-w');
        return `wire stroke=${getComputedStyle(wire).stroke} tag cursor=${getComputedStyle(label).cursor}`;
      });
      await step('hover card', async () => {
        const subject = subjectAt(label);
        const card = await cardFor(subject);
        const content = cardContent(subject, card);
        return card ? `${card.name} ${card.dataType} uses=${card.uses} writers=${card.writerCount} rows=${content.filter(Boolean).length}` : 'no card';
      });
      await step('instruction help', async () => {
        const symbol = view.el.querySelector('.rung-svg .rg-sym');
        const subject = subjectAt(symbol);
        return subject ? `${subject.text}: ${subject.help}` : 'no help on the first symbol';
      });
      await step('cross-reference', async () => {
        await app.showXref(label.dataset.tag, shownRoutine);
        const hits = view.el.querySelectorAll('.rung-svg .hit').length;
        return `${panel.xref ? panel.xref.name : 'none'} rows=${panel.rows()} marked=${hits} panel=${panel.isOpen()}`;
      });
      await step('jump from a row', async () => {
        const rows = panel.xref ? panel.xref.rows : [];
        const row = rows[rows.length - 1];
        if (!row || !row.target) return 'no row';
        await app.openTarget(row.target);
        const tab = activeTab();
        const flashed = tab.view.el.querySelectorAll('.flash').length;
        return `${tab.title} position=${row.target.position} flashed=${flashed}`;
      });
    }
    await step('search', async () => {
      panel.show('search');
      await panel.search(label ? label.dataset.tag.slice(0, 5) : 'a');
      return `hits=${panel.hits ? panel.hits.length : 0} rows=${panel.rows()}`;
    });
    await step('palette', async () => {
      palette.open();
      const all = await palette.type('');
      const found = await palette.type(label ? label.dataset.tag.slice(0, 5) : 'theme');
      const open = palette.isOpen();
      palette.close();
      return `open=${open} listed=${all.length} found=${found.length}`;
    });
    await step('diagnostics', async () => {
      panel.show('problems');
      return `${state.doc.diagnostics.length} listed rows=${$('panel').querySelectorAll('tbody tr').length}`;
    });
    await step('file facts', async () => {
      panel.show('file');
      const rows = [...$('panel').querySelectorAll('table.facts tbody tr')].map((row) => row.firstChild.textContent);
      return `${state.facts ? state.facts.headline : 'none'} | ${rows.join(', ')}`;
    });
    await step('saving', async () => {
      const routine = outButtons(view.el);
      const list = allNodes(state.doc.tree).find((node) => node.target && node.target.type === 'tags');
      if (!list) return `routine: ${routine} | no tag list`;
      await app.openTarget(list.target);
      const tags = activeTab().view;
      return `routine: ${routine} | tags: ${outButtons(tags.el)}`;
    });
    await step('tabs', async () => `${state.tabs.filter((tab) => tab.group === 'explorer').map((tab) => tab.title).join(' | ')}`);
    await step('roles', async () => {
      setActivity('protection');
      const protection = activeTab().view;
      await protection.settled();
      const routines = state.tabs.filter((tab) => tab.view.loadRoles);
      await Promise.all(routines.map((tab) => tab.view.loadRoles()));
      const roles = protection.roles;
      const onRungs = routines.reduce((sum, tab) => sum + tab.view.el.querySelectorAll('.rs .rc').length, 0);
      const badges = protection.el.querySelectorAll('.rc .ai').length;
      const saving = outButtons(protection.el);
      setActivity('explorer');
      return `${roles.state} model=${roles.model} labelled=${roles.labelled} shown=${protection.labelling().protective} rows=${protection.count().lines} ` +
        `badges=${badges} on rungs=${onRungs}${roles.note ? ' note' : ''} saving: ${saving}`;
    });
  }

  if (state.comparison) {
    setActivity('compare');
    const view = activeTab().view;
    await step('comparison', async () => {
      // Whichever layout was kept, the walk starts side by side.
      view.setMode(false);
      await view.drawn();
      const side = view.count();
      const before = view.el.querySelectorAll('svg.rung-svg').length;
      view.setMode(true);
      await view.drawn();
      await new Promise((resolve) => setTimeout(resolve, REDRAW_MS));
      const inPlace = view.count();
      view.setMode(false);
      return `changes=${state.comparison.changes.length} sentences=${$('side').querySelectorAll('.sl').length} ` +
        `side-by-side drawings=${before} lines=${side.lines} in-place drawings=${inPlace.drawings} ` +
        `marked=${view.el.querySelectorAll('[data-state]').length}`;
    });
    await step('protective changes', async () => {
      await view.rolesShown;
      return `${view.roleMarks()} of ${state.comparison.changes.length}`;
    });
    await step('saving a comparison', async () => {
      panel.show('file');
      const dates = [...view.el.querySelectorAll('.fact')].length;
      const columns = $('panel').querySelectorAll('table.facts thead th').length;
      return `${outButtons(view.el, '.bar')} | dates over the sides=${dates} | file facts columns=${columns}`;
    });
    await step('pick a sentence', async () => {
      const last = state.comparison.changes.length - 1;
      await view.pick(last);
      return `card ${last} flashed=${view.el.querySelectorAll('.chg.flash').length}`;
    });
  }
  // Every item of the status bar ends inside it, and what did not fit was left out whole.
  await step('status bar', async () => {
    const bar = $('status');
    const edge = bar.getBoundingClientRect().right;
    const items = [...bar.children].filter((item) => !item.classList.contains('g'));
    const shown = items.filter((item) => !item.hidden);
    const cut = shown.filter((item) => item.getBoundingClientRect().right > edge + 0.5 || (!item.classList.contains('name') && item.scrollWidth > item.offsetWidth + 14));
    if (cut.length) throw new Error(`cut off: ${cut.map((item) => item.textContent.trim()).join(' | ')}`);
    const leftOut = items.filter((item) => item.hidden).map((item) => item.textContent.trim());
    return `fits in ${Math.round(bar.clientWidth)}px shown=${shown.length} left out=${leftOut.length ? leftOut.join(' | ') : 'nothing'}`;
  });
  if (choose) {
    await step('chosen', async () => {
      app.chooseTheme('dark');
      if (rolesOn()) app.toggleRoles();
      const compare = state.comparison && activeTab().view;
      if (compare && compare.setMode) compare.setMode(true);
      else app.setInPlace(true);
      await new Promise((resolve) => setTimeout(resolve, KEPT_MS));
      return `theme=${chosen()} labels=${rolesOn() ? 'on' : 'off'} layout=${state.inPlace ? 'inPlace' : 'side'}`;
    });
  }
  return steps;
}

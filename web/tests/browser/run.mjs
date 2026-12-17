// The built page in a real browser: what cannot be checked without one.
//
//   node web/tests/browser/run.mjs <built folder> [--files <folder>] [--only <name>,<name>]
//
// One headless Chrome is started (the one at $CHROME, or Google Chrome
// where macOS keeps it) and the folder is served from this computer on a
// port of its own. Each run prints one line, `ok` or `FAILED`, with what
// it measured; the exit status is the number of runs that failed.
//
// `--files` names a folder with two controller programs to open: `mid.L5X`,
// a program whose tags take the model the better part of a minute, and
// `large.L5X`, one of tens of megabytes. They are not in the repository;
// the runs that need them are left out without them.

import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { sleep, startChrome, startHost, until } from './harness.mjs';

const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : null);
const built = resolve(args[0] || 'dist-web');
const files = option('--files') ? resolve(option('--files')) : null;
const only = option('--only') ? option('--only').split(',') : null;
const has = (name) => !!files && existsSync(join(files, name));
// The repository, whose example programs and fixtures every run may open.
const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const EXAMPLES = ['repo/examples/motor_before.L5X', 'repo/examples/motor_after.L5X'];

const WEIGHTS = '/roles/tag-roles.safetensors';

// ---------------------------------------------------------------- the page, as a person uses it

const status = (page) => page.run(`document.getElementById('status').textContent`);
const onStartCard = (page) => page.run(`document.body.classList.contains('start')`);

// Opens the page as a first visit, with no choice kept from a run before;
// `kept` leaves the choices as the last page left them.
async function loaded(page, url, { kept = false } = {}) {
  if (!kept) await page.send('Storage.clearDataForOrigin', { origin: new URL(url).origin, storageTypes: 'local_storage' });
  await page.go(url);
  await until('the page to draw', () => page.run(`!!document.getElementById('start') && !document.getElementById('splash')`).catch(() => false));
}

// Drops files served by the test's host on the page, as a person drops
// them: a name is a file of `--files`, a path with a folder (`repo/...`) a
// file of the repository.
async function drop(page, names) {
  await page.run(`
    const transfer = new DataTransfer();
    for (const name of ${JSON.stringify(names)}) {
      const response = await fetch('/' + (name.includes('/') ? name : 'files/' + name));
      transfer.items.add(new File([await response.blob()], name.split('/').pop()));
    }
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: transfer }));
    return true;`);
}

// A file is open when the status bar names it and its first view is drawn:
// a routine, or the Protection view where that is the view a person keeps.
const opened = (page, name, within = 120000) => until(`${name} to open`, async () => (await status(page)).includes(name) && page.run(`!!document.querySelector('.rung-svg, .view.sel:not([hidden])')`), { within });

// How the labelling of the open file ended: the count of protective tags,
// or the words the status bar has in place of one.
function labelled(page, within = 180000) {
  return until('the labels to settle', async () => {
    const text = await status(page);
    const count = /(\d+) protective/.exec(text);
    if (count) return { protective: Number(count[1]) };
    if (text.includes('No tags read')) return { nothingRead: true };
    return text.includes('AI labels stopped') ? { stopped: true } : null;
  }, { within, every: 250 });
}

const reading = (page) => until('tags to be read', async () => {
  const found = /Reading tags: (\d+) of (\d+)/.exec(await status(page));
  return found && Number(found[1]) > 0 ? { done: Number(found[1]), total: Number(found[2]) } : null;
}, { within: 60000 });

const close = (page) => page.run(`document.querySelector('#status button[aria-label="Close"]').click(); return true;`);

const sample = async (page) => {
  await page.run(`document.querySelector('#start .sample').click(); return true;`);
  await opened(page, 'Reclaim_Line.L5X');
};

const press = (page, selector, text) => page.run(`
  const el = [...document.querySelectorAll(${JSON.stringify(selector)})].find((el) => el.textContent.includes(${JSON.stringify(text || '')}));
  el.click();
  return true;`);
const compared = (page) => until('the comparison', () => page.run(`!!document.querySelector('.view:not([hidden]) .seg')`));

// ---------------------------------------------------------------- the runs

const runs = {};

// The sample opens, its tags are labelled, and Close gives everything back:
// the core's worker at once, the labelling workers once they have been idle.
runs.sample_labels_and_close = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  const labels = await labelled(page);
  if (!(labels.protective > 0)) throw new Error(`the sample has ${JSON.stringify(labels)}`);
  const working = { core: page.workerCount('core-worker.js'), labelling: page.workerCount('label-worker.js') };
  await close(page);
  await until('the start card', () => onStartCard(page));
  await until('the core to end', () => page.workerCount('core-worker.js') === 0, { within: 5000 });
  await until('the idle labelling workers to end', () => page.workerCount('label-worker.js') === 0, { within: 45000, every: 500 });
  // Opened again, it is read and labelled again.
  await sample(page);
  const again = await labelled(page);
  if (again.protective !== labels.protective) throw new Error(`${again.protective} protective the second time, ${labels.protective} the first`);
  await page.close();
  return { protective: labels.protective, workersWhileOpen: working, errors: page.errors };
};

// The label workers of a page, by the protocol's name for each.
const labelWorkers = (page) => [...page.workers].filter(([, name]) => name === 'label-worker.js').map(([worker]) => worker);
// Makes a worker throw an error that nothing in it catches. A worker that
// ended as it was asked never answers, and is not waited for.
const breakWorker = (chrome, worker) => Promise.race([
  chrome.send('Runtime.evaluate', { expression: `setTimeout(() => { throw new Error('broken by the test'); }, 0); 1` }, worker).catch(() => {}),
  sleep(2000),
]);

// Two labelling workers break part of the way: they are replaced, their
// cards are dealt again, and the file ends with the labels it gets
// undisturbed.
runs.workers_that_break_are_replaced = async ({ chrome, host }) => {
  if (!has('mid.L5X')) return { skipped: 'no mid.L5X' };
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await drop(page, ['mid.L5X']);
  await opened(page, 'mid.L5X');
  const undisturbed = await labelled(page);
  await close(page);
  await until('the start card', () => onStartCard(page));

  await drop(page, ['mid.L5X']);
  await opened(page, 'mid.L5X');
  const brokenAt = await reading(page);
  const broken = labelWorkers(page).slice(0, 2);
  for (const worker of broken) await breakWorker(chrome, worker);
  await until('the broken workers to be ended', () => broken.every((worker) => !page.workers.has(worker)), { within: 10000 });
  const disturbed = await labelled(page);
  await page.close();
  if (disturbed.protective !== undisturbed.protective) throw new Error(`${JSON.stringify(disturbed)} after two workers broke, ${JSON.stringify(undisturbed)} undisturbed`);
  return { undisturbed, disturbed, brokenAt, workersBroken: broken.length };
};

// A worker that goes silent (it is closed from inside, and says nothing)
// is found out by the wait for its answer, and replaced.
runs.a_silent_worker_is_replaced = async ({ chrome, host }) => {
  if (!has('mid.L5X')) return { skipped: 'no mid.L5X' };
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await drop(page, ['mid.L5X']);
  await opened(page, 'mid.L5X');
  await reading(page);
  await chrome.send('Runtime.evaluate', { expression: `self.onmessage = null; 1` }, labelWorkers(page)[0]);
  const from = Date.now();
  const labels = await labelled(page, 240000);
  await page.close();
  if (!(labels.protective >= 0)) throw new Error(`labels ${JSON.stringify(labels)} after a worker went silent`);
  return { labels, seconds: Math.round((Date.now() - from) / 1000) };
};

// Workers that keep breaking: the file says its labels stopped, and the
// next file is labelled by new workers.
runs.labels_that_cannot_run_say_so = async ({ chrome, host }) => {
  if (!has('mid.L5X')) return { skipped: 'no mid.L5X' };
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await drop(page, ['mid.L5X']);
  await opened(page, 'mid.L5X');
  await reading(page);
  let ended = null;
  const breaking = (async () => {
    while (!ended) {
      for (const worker of labelWorkers(page)) await breakWorker(chrome, worker);
      await sleep(300);
    }
  })();
  ended = await labelled(page);
  await breaking;
  if (!ended.stopped) throw new Error(`labels ${JSON.stringify(ended)} though every worker broke`);
  const shown = await page.run(`[...document.querySelectorAll('.rs, .rl-trip, .rl-condition, .rl-bypass')].length`);
  if (shown) throw new Error(`${shown} marks are still drawn after the labels stopped`);
  await close(page);
  await until('the start card', () => onStartCard(page));
  await sample(page);
  const next = await labelled(page);
  await page.close();
  if (!(next.protective > 0)) throw new Error(`the next file has ${JSON.stringify(next)}`);
  return { first: ended, next };
};

// The weights do not arrive: the file says its labels stopped. When the
// host is well again the next file is labelled, without a reload.
runs.weights_that_do_not_arrive = async ({ chrome }) => {
  // A host of its own: an address this browser holds no offline copy of.
  const host = await startHost({ '/': built });
  host.fault = (path) => (path === WEIGHTS ? { status: 503 } : null);
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  const first = await labelled(page);
  host.fault = () => null;
  await close(page);
  await until('the start card', () => onStartCard(page));
  await sample(page);
  const second = await labelled(page);
  await page.close();
  await host.down();
  if (!first.stopped) throw new Error(`labels ${JSON.stringify(first)} with no weights`);
  if (!(second.protective > 0)) throw new Error(`labels ${JSON.stringify(second)} once the weights could be fetched`);
  return { first, second };
};

// A large file opened and closed over and over: the memory after each
// Close, which must not climb.
runs.open_and_close_a_large_file = async ({ chrome, host }) => {
  if (!has('large.L5X')) return { skipped: 'no large.L5X' };
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sleep(2000);
  const atStart = chrome.memory();
  const rounds = [];
  for (let round = 0; round < 6; round += 1) {
    await drop(page, ['large.L5X']);
    await opened(page, 'large.L5X', 300000);
    await sleep(3000);
    const open = chrome.memory();
    await close(page);
    await until('the start card', () => onStartCard(page));
    await sleep(4000);
    rounds.push({ open, closed: chrome.memory(), workers: page.workers.size });
  }
  const idleEnded = await until('the idle labelling workers to end', () => page.workerCount('label-worker.js') === 0, { within: 60000, every: 500 }).catch(() => false);
  await sleep(3000);
  const atEnd = chrome.memory();
  await page.close();
  const result = { megabytes: { atStart, rounds, atEnd }, idleWorkersEnded: idleEnded };
  const climb = rounds[rounds.length - 1].closed - rounds[0].closed;
  const wrong = [];
  if (climb > 150) wrong.push(`memory after Close climbed ${climb} MB over ${rounds.length} rounds`);
  if (!idleEnded) wrong.push('the idle labelling workers were not ended');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// A drawing with anything in it that rung-render does not write is not
// put on the page; and how long the page takes to place real drawings.
runs.drawings_are_checked_before_they_are_placed = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  const name = has('mid.L5X') ? 'mid.L5X' : null;
  if (name) {
    await drop(page, [name]);
    await opened(page, name);
  } else {
    await sample(page);
  }
  const found = await page.run(`
    const { drawing } = await import('./dom.js');
    const { call } = await import('./api.js');
    const view = document.querySelector('.view[data-routine]');
    const doc = Number(view.dataset.doc);
    // The rungs of the routine shown and of the routines numbered after it.
    const drawings = [];
    for (let routine = Number(view.dataset.routine), missing = 0; drawings.length < 4000 && missing < 50; routine += 1) {
      for (let start = 0; drawings.length < 4000; start += 200) {
        const rungs = await call('rungs', { doc, routine, start, count: 200 }).catch(() => null);
        missing = rungs ? 0 : missing + 1;
        if (!rungs || !rungs.length) break;
        drawings.push(...rungs.map((rung) => rung.svg).filter(Boolean));
      }
    }
    const good = drawings[0];
    const inside = (extra) => good.replace('</svg>', extra + '</svg>');
    const onRoot = (extra) => good.replace('<svg ', '<svg ' + extra + ' ');
    window.ranByADrawing = 0;
    const hostile = {
      'an event handler': onRoot('onload="window.ranByADrawing += 1"'),
      'an image with a handler': inside('<image href="x" onerror="window.ranByADrawing += 1"/>'),
      'a script': inside('<script>window.ranByADrawing += 1</' + 'script>'),
      'a link': inside('<a href="https://example.invalid/"><text>x</text></a>'),
      'a reference out of the drawing': inside('<use href="https://example.invalid/a.svg#b"/>'),
      'an old-style reference': inside('<use xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="#b"/>'),
      'a style that fetches': onRoot('style="background: url(https://example.invalid/a.png)"'),
      'a fill that fetches': inside('<rect width="1" height="1" class="x" fill="url(https://example.invalid/a.svg#b)"/>'),
      'a class that is a url': inside('<rect width="1" height="1" class="url(x)"/>'),
      'html inside': inside('<foreignObject><div xmlns="http://www.w3.org/1999/xhtml" onclick="window.ranByADrawing += 1">x</div></foreignObject>'),
      'an animation': inside('<animate attributeName="x" to="1"/>'),
      'a style element': inside('<style>* { background: url(https://example.invalid/) }</style>'),
      'an element of another kind': inside('<div xmlns="http://www.w3.org/1999/xhtml">x</div>'),
      'not a drawing': '<div>x</div>',
      'two drawings': good + good,
      'markup that does not end': good.slice(0, -10),
      'nothing': '',
    };
    const placed = Object.entries(hostile).filter(([, svg]) => !drawing(svg).classList.contains('bad')).map(([what]) => what);
    const shown = !drawing(good).classList.contains('bad') && !!drawing(good).querySelector('svg.rung-svg');
    await new Promise((resolve) => setTimeout(resolve, 200));

    // The way the page placed a drawing before: written into the page's
    // own document, with the names of its elements checked afterwards.
    const names = new Set(['svg', 'g', 'path', 'rect', 'circle', 'text', 'title']);
    const before = (svg) => {
      const box = document.createElement('div');
      box.className = 'bd';
      box.innerHTML = svg;
      const root = box.firstElementChild;
      const ok = box.childElementCount === 1 && root && root.localName === 'svg' && [...box.querySelectorAll('*')].every((el) => names.has(el.localName));
      for (const title of box.querySelectorAll('g.rg-el > title')) title.remove();
      return ok ? box : null;
    };
    const time = (place) => {
      const holder = document.createElement('div');
      document.body.append(holder);
      const from = performance.now();
      for (const svg of drawings) holder.append(place(svg));
      void holder.offsetHeight;
      const took = performance.now() - from;
      holder.remove();
      return took;
    };
    const timings = { before: [], now: [] };
    for (let round = 0; round < 5; round += 1) {
      timings.before.push(time(before));
      timings.now.push(time(drawing));
    }
    const middle = (values) => Math.round(values.sort((a, b) => a - b)[2] * 10) / 10;
    return { placed, shown, ran: window.ranByADrawing, drawings: drawings.length, characters: drawings.reduce((sum, svg) => sum + svg.length, 0),
      msBefore: middle(timings.before), msNow: middle(timings.now) };`);
  await page.close();
  if (found.placed.length || found.ran || !found.shown) throw new Error(`placed: ${found.placed.join(', ') || 'none'}; scripts run: ${found.ran}; a real drawing shown: ${found.shown}`);
  return found;
};

// ---------------------------------------------------------------- the page's own manners

const view = (page) => page.run(`document.querySelector('#ed .view:not([hidden])').innerText`);
const rect = (selector) => `(() => { const box = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return { left: box.left, right: box.right }; })()`;

// A file of which the model reads no tag says so, in the status bar and in
// the protection view; it does not say the build has no model.
runs.a_file_with_no_tag_to_read_says_so = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await drop(page, ['repo/crates/rung-siemens/tests/fixtures/source_minimal/OldStyle.awl']);
  await until('the file to open', async () => (await status(page)).includes('OldStyle.awl'));
  const labels = await labelled(page);
  await press(page, '#act button[data-act="protection"]');
  const shown = await view(page);
  await page.close();
  if (!labels.nothingRead || shown.trim() !== 'No tags read.') throw new Error(`the status bar has ${JSON.stringify(labels)}, the view "${shown}"`);
  return { labels, shown };
};

// Close puts the panel away with the file it was about: a comparison
// opened next does not come up over a panel that says no file is open.
runs.close_puts_the_panel_away = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  await press(page, '#act button[data-act="search"]');
  const open = await page.run(`document.getElementById('panel').classList.contains('on')`);
  await close(page);
  await until('the start card', () => onStartCard(page));
  await drop(page, EXAMPLES);
  await compared(page);
  const after = await page.run(`document.getElementById('panel').classList.contains('on')`);
  await page.close();
  if (!open || after) throw new Error(`the panel was ${open ? 'open' : 'not open'} before Close and ${after ? 'open' : 'closed'} after`);
  return { open, after };
};

// A tag is clicked and the file closed before the tag's uses come back:
// the answer is about a file that is gone, and the panel stays away.
runs.an_answer_for_a_closed_file_is_dropped = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  const clickATagAnd = (then) => page.run(`
    const tag = document.querySelector('#ed .view:not([hidden]) .bd [data-tag]');
    if (!tag) return false;
    tag.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    ${then}
    await new Promise((resolve) => setTimeout(resolve, 1500));
    return true;`);
  const panelOpen = () => page.run(`document.getElementById('panel').classList.contains('on')`);
  const toast = () => page.run(`document.getElementById('toast').classList.contains('bad')`);
  // Left open, the click lists the tag's uses.
  if (!(await clickATagAnd(''))) throw new Error('the sample shows no tag to click');
  const listed = await panelOpen();
  await page.run(`document.querySelector('#panel button[aria-label="Close panel"]').click(); return true;`);
  await clickATagAnd(`document.querySelector('#status button[aria-label="Close"]').click();`);
  const afterClose = { panel: await panelOpen(), problem: await toast(), start: await onStartCard(page) };
  // Another file is on its way in when the tag is clicked: the answer, which
  // comes after it, is not shown as the new file's, nor as a problem with it.
  await sample(page);
  await page.run(`
    const transfer = new DataTransfer();
    transfer.items.add(new File([await (await fetch('/repo/examples/motor_before.L5X')).blob()], 'motor_before.L5X'));
    // The click is made the moment the page says the new file is being read.
    const clicked = new Promise((resolve) => {
      new MutationObserver((changes, observer) => {
        if (!document.querySelector('#status .busy')) return;
        observer.disconnect();
        document.querySelector('#ed .view:not([hidden]) .bd [data-tag]').dispatchEvent(new MouseEvent('click', { bubbles: true }));
        resolve(true);
      }).observe(document.getElementById('status'), { childList: true, subtree: true });
      setTimeout(() => resolve(false), 20000);
    });
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: transfer }));
    return clicked;`).then((clicked) => { if (!clicked) throw new Error('the page did not say it was reading'); });
  await opened(page, 'motor_before.L5X');
  await sleep(1500);
  const afterAnother = { panel: await panelOpen(), problem: await toast() };
  await page.close();
  const result = { listed, afterClose, afterAnother, errors: page.errors };
  if (!listed) throw Object.assign(new Error('a click on a tag did not list its uses'), { result });
  if (afterClose.panel || afterClose.problem || !afterClose.start) throw Object.assign(new Error('something of the closed file came back after Close'), { result });
  if (afterAnother.panel || afterAnother.problem) throw Object.assign(new Error('the next file was given the answer of the one before'), { result });
  if (page.errors.length) throw Object.assign(new Error('the page had errors'), { result });
  return result;
};

// Files opened and closed as fast as the page lets a person: each Close
// lands while the tags are still being read. Nothing of a closed file comes
// back, and the file left open at the end is labelled as it is alone.
runs.files_opened_and_closed_quickly = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  const alone = {};
  for (const [name, open] of [['motor_before.L5X', () => drop(page, ['repo/examples/motor_before.L5X']).then(() => opened(page, 'motor_before.L5X'))], ['Reclaim_Line.L5X', () => sample(page)]]) {
    await open();
    alone[name] = await labelled(page);
    await close(page);
    await until('the start card', () => onStartCard(page));
  }
  let text = '';
  const ROUNDS = 12;
  for (let round = 0; round < ROUNDS; round += 1) {
    await page.run(`document.querySelector('#start .sample').click(); return true;`);
    await until('the sample', () => page.run(`!!document.querySelector('#status button[aria-label="Close"]')`), { every: 5 });
    if (round % 3 === 2) await sleep(40 * round);
    await close(page);
    const state = await page.run(`({ start: document.body.classList.contains('start'), status: document.getElementById('status').textContent, panel: document.getElementById('panel').classList.contains('on') })`);
    if (!state.start || !state.status.startsWith('No file open') || state.panel) throw Object.assign(new Error(`round ${round}: Close left something of the file`), { result: state });
  }
  // What the closed files were still owed does not arrive later.
  await sleep(3000);
  const quiet = await page.run(`({ start: document.body.classList.contains('start'), status: document.getElementById('status').textContent, panel: document.getElementById('panel').classList.contains('on'), toast: document.getElementById('toast').classList.contains('bad') })`);
  // Two files opened one straight after the other: the page ends on one of them, with its own labels.
  await page.run(`
    document.querySelector('#start .sample').click();
    const transfer = new DataTransfer();
    transfer.items.add(new File([await (await fetch('/repo/examples/motor_before.L5X')).blob()], 'motor_before.L5X'));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: transfer }));
    return true;`);
  await sleep(3000);
  const last = ['Reclaim_Line.L5X', 'motor_before.L5X'].find((name) => text.includes(name), text = await status(page));
  const again = await labelled(page);
  await close(page);
  await until('the idle labelling workers to end', () => page.workerCount('label-worker.js') === 0, { within: 45000, every: 500 });
  await page.close();
  const result = { rounds: ROUNDS, alone, quiet, last, again, errors: page.errors };
  if (!quiet.start || !quiet.status.startsWith('No file open') || quiet.panel || quiet.toast) throw Object.assign(new Error('something of a closed file came back'), { result });
  if (!last || JSON.stringify(again) !== JSON.stringify(alone[last])) throw Object.assign(new Error('the file left open is not labelled as it is alone'), { result });
  if (page.errors.length) throw Object.assign(new Error('the page had errors'), { result });
  return result;
};

// The Tab key walks the page in the order it is laid out, comes round
// again, and is never taken into a panel that is closed. A program chosen
// from an archive's list with the keyboard opens.
runs.the_keyboard_goes_round_the_page = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  const key = async (name, code, modifiers = 0) => {
    const text = name === 'Enter' ? { text: '\r' } : {};
    for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: name, code: name, windowsVirtualKeyCode: code, modifiers, ...(type === 'keyDown' ? text : {}) });
  };
  // As they come in the page: the link to the desktop app is written after the editor and its panel.
  const REGIONS = ['act', 'side', 'split', 'tabs', 'crumb', 'ed', 'panel', 'ident', 'status'];
  const where = () => page.run(`
    const el = document.activeElement;
    if (!el || el === document.body) return null;
    const region = ${JSON.stringify(REGIONS)}.find((id) => el.closest('#' + id));
    if (!el.dataset.walk) el.dataset.walk = String(document.querySelectorAll('[data-walk]').length + 1);
    return { region: region || el.id || el.tagName, stop: Number(el.dataset.walk), shown: el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden' };`);
  // From the first control of the page, until the focus is on it again.
  const walk = async (most) => {
    await page.run(`document.querySelector('#act button').focus(); return true;`);
    const stops = [await where()];
    for (let press = 0; press < most; press += 1) {
      await key('Tab', 9);
      const at = await where();
      // The browser's own controls are passed on the way round.
      if (!at) continue;
      if (at.stop === stops[0].stop) return stops;
      stops.push(at);
    }
    return stops;
  };
  const stops = await walk(600);
  const regions = stops.map((stop) => stop.region).filter((region, index, all) => region !== all[index - 1]);
  const wrong = [];
  if (stops.length >= 600) wrong.push('the Tab key did not come round in 600 presses');
  if (stops.some((stop) => !stop.shown)) wrong.push('the focus went to something that is not shown');
  if (new Set(stops.map((stop) => stop.stop)).size !== stops.length) wrong.push('the focus came to one stop twice in a round');
  if (regions.includes('panel')) wrong.push('the focus went into the closed panel');
  const order = regions.map((region) => REGIONS.indexOf(region));
  if (order.some((at, index) => at < 0 || (index && at <= order[index - 1]))) wrong.push(`the regions came in the order ${regions.join(' ')}`);
  // With the panel open its controls are stops, after the editor's.
  await press(page, '#act button[data-act="search"]');
  const withPanel = (await walk(600)).map((stop) => stop.region).filter((region, index, all) => region !== all[index - 1]);
  if (!withPanel.includes('panel')) wrong.push('the open panel was passed over');
  // The palette takes the focus, and Escape closes it.
  await key('k', 75, 2);
  await until('the palette', () => page.run(`document.getElementById('pal').classList.contains('on') && document.activeElement.id === 'palq'`), { within: 5000 }).catch(() => wrong.push('the palette did not take the focus'));
  await key('Escape', 27);
  if (await page.run(`document.getElementById('pal').classList.contains('on')`)) wrong.push('Escape did not close the palette');
  let chosen = null;
  if (has('line-backups.zip')) {
    await drop(page, ['line-backups.zip']);
    await until('the list', () => page.run(`!!document.querySelector('.view:not([hidden]) .wel .lk')`));
    const name = await page.run(`const link = document.querySelector('.view:not([hidden]) .wel .lk'); link.focus(); return link.firstChild.textContent;`);
    await key('Enter', 13);
    chosen = name.split('/').pop();
    await until(`${chosen} to open`, async () => (await status(page)).includes(chosen), { within: 60000 }).catch(() => wrong.push('Enter on a listed program did not open it'));
  }
  await page.close();
  const result = { stops: stops.length, regions, withPanel, chosen, errors: page.errors };
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// A row of the tree that leads nowhere (a module under I/O Configuration)
// does not light up under the pointer or take the keyboard's focus.
runs.a_tree_row_that_opens_nothing_is_not_offered = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await sample(page);
  const at = await page.run(`
    for (const row of document.querySelectorAll('#side [role=tree] .it')) if (row.querySelector('.lb').textContent === 'I/O Configuration') row.click();
    const plain = [...document.querySelectorAll('#side [role=tree] .it.plain')].find((row) => row.getClientRects().length);
    if (!plain) return null;
    const box = plain.getBoundingClientRect();
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };`);
  if (!at) throw new Error('the sample has no row that leads nowhere');
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: at.x, y: at.y });
  const row = await page.run(`
    const plain = document.querySelector('#side [role=tree] .it.plain:hover');
    const style = plain && getComputedStyle(plain);
    return plain ? { background: style.backgroundColor, cursor: style.cursor, focusable: plain.tabIndex >= 0 } : null;`);
  await page.close();
  if (!row || row.background !== 'rgba(0, 0, 0, 0)' || row.cursor !== 'default' || row.focusable) throw new Error(`under the pointer the row is ${JSON.stringify(row)}`);
  return row;
};

// In a window 800 px wide the link to the desktop app stands beside the
// path, not over its end, and the tab that is open is in sight.
runs.a_narrow_window_keeps_the_path_and_the_open_tab_in_sight = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await page.send('Emulation.setDeviceMetricsOverride', { width: 800, height: 700, deviceScaleFactor: 1, mobile: false });
  await loaded(page, host.url);
  await sample(page);
  // Every routine of the sample, each in a tab of its own.
  const tabs = await page.run(`
    for (const row of [...document.querySelectorAll('#side [role=tree] .it')].filter((row) => row.querySelector('.ic.ld'))) row.click();
    await new Promise((resolve) => setTimeout(resolve, 500));
    return document.querySelectorAll('#tabs .tab').length;`);
  const found = await page.run(`return ({ crumb: ${rect('#crumb')}, name: ${rect('#crumb b')}, link: ${rect('#ident')}, strip: ${rect('#tabs')}, tab: ${rect('#tabs .tab.on')} })`);
  await page.close();
  const wrong = [];
  if (found.crumb.right > found.link.left + 0.5 || found.name.right > found.link.left + 0.5) wrong.push('the link is over the path');
  if (found.tab.left < found.strip.left - 0.5 || found.tab.right > found.strip.right + 0.5) wrong.push('the open tab is cut off');
  if (tabs < 4) wrong.push(`only ${tabs} tabs were open`);
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result: found });
  return { tabs, ...found };
};

// An archive that holds several programs lists them, and the one chosen opens.
runs.an_archive_of_several_programs_is_a_list_to_choose_from = async ({ chrome, host }) => {
  if (!has('line-backups.zip')) return { skipped: 'no line-backups.zip' };
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await drop(page, ['line-backups.zip']);
  const listed = await until('the list', () => page.run(`
    const view = document.querySelector('.view:not([hidden]) .wel');
    if (!view || !view.querySelector('h3').textContent.startsWith('Controller programs in')) return null;
    return [...view.querySelectorAll('.lk')].map((link) => link.firstChild.textContent);`));
  await press(page, '.view:not([hidden]) .wel .lk', listed[0]);
  const name = listed[0].split('/').pop();
  await until(`${name} to open`, async () => (await status(page)).includes(name));
  await page.close();
  return { listed, opened: name, errors: page.errors };
};

// ---------------------------------------------------------------- what is kept

// What the page shows of a person's choices.
const choices = (page) => page.run(`
  const on = (selector) => { const el = document.querySelector(selector); return el ? (el.dataset.act || el.textContent) : null; };
  return {
    theme: ['dark', 'light', 'hc'].find((name) => document.body.classList.contains(name)),
    labels: [...document.querySelectorAll('#status button')].find((button) => button.textContent === 'AI labels').getAttribute('aria-pressed') === 'true',
    side: Number(document.getElementById('split').getAttribute('aria-valuenow')),
    layout: on('.view:not([hidden]) .seg button.on'),
    view: on('#act button.on'),
  };`);
// A theme, the AI labels off, a wider side bar, the layout of a change and
// the view that was open are chosen; the browser is quit and started again
// on the same profile, and the page is as it was left.
runs.choices_outlast_the_browser = async ({ host }) => {
  const profile = mkdtempSync(join(tmpdir(), 'rung-kept-'));
  try {
    const first = await startChrome({ profile });
    let page = await first.openPage();
    await loaded(page, host.url);
    await sample(page);
    await press(page, '#status button', 'Dark');
    await press(page, '#status button', 'AI labels');
    await page.run(`for (let step = 0; step < 3; step += 1) document.getElementById('split').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' })); return true;`);
    await drop(page, EXAMPLES);
    await compared(page);
    await press(page, '.view:not([hidden]) .seg button', 'In place');
    const layout = (await choices(page)).layout;
    await press(page, '#act button[data-act="protection"]');
    const chosen = { ...(await choices(page)), layout };
    await first.quit();

    const second = await startChrome({ profile });
    page = await second.openPage();
    await loaded(page, host.url, { kept: true });
    const atStart = await choices(page);
    await sample(page);
    const view = (await choices(page)).view;
    await drop(page, EXAMPLES);
    await compared(page);
    const again = { ...atStart, view, layout: (await choices(page)).layout };
    await second.quit();
    const lost = Object.keys(chosen).filter((name) => again[name] !== chosen[name]);
    const result = { chosen, again, errors: page.errors };
    if (chosen.theme !== 'dark' || chosen.labels || !(chosen.side > 270) || chosen.layout !== 'In place' || chosen.view !== 'protection') {
      throw Object.assign(new Error('the choices were not made'), { result });
    }
    if (lost.length) throw Object.assign(new Error(`not kept: ${lost.join(', ')}`), { result });
    return result;
  } finally {
    rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  }
};

// Makes the choices a person can make, and says what the page shows of them.
async function choose(page) {
  await press(page, '#status button', 'Dark');
  await press(page, '#status button', 'AI labels');
  await page.run(`for (let step = 0; step < 3; step += 1) document.getElementById('split').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' })); return true;`);
  await press(page, '#act button[data-act="protection"]');
  return choices(page);
}
const stored = (page) => page.run(`
  try { return Object.keys(localStorage).filter((name) => name.startsWith('rung.')).length; } catch (problem) { return problem.name; }`);

// A browser that gives the page no storage, as one set to block a site's
// data does: reading it throws, and no offline copy may be made. The page
// opens, a file opens and is labelled, and a choice holds while the page
// is open. This Chrome has no such setting to turn on, so the page is given
// what such a browser gives: a `localStorage` that throws, and a
// registration that is refused.
runs.a_browser_that_keeps_nothing = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `
    Object.defineProperty(window, 'localStorage', { get() { throw new DOMException('The operation is insecure.', 'SecurityError'); } });
    if (navigator.serviceWorker) navigator.serviceWorker.register = () => Promise.reject(new DOMException('The operation is insecure.', 'SecurityError'));` });
  await loaded(page, host.url);
  const kept = await stored(page);
  const atStart = await choices(page);
  await sample(page);
  const labels = await labelled(page);
  const chosen = await choose(page);
  // The choices are those of the page for as long as it is open: another file opens in the view chosen.
  await close(page);
  await until('the start card', () => onStartCard(page));
  await sample(page);
  const still = await choices(page);
  // Loaded again, the page starts as a first visit does.
  await loaded(page, host.url, { kept: true });
  const again = await choices(page);
  await page.close();
  const result = { kept, atStart, labels, chosen, still, again, errors: page.errors };
  const wrong = [];
  if (kept !== 'SecurityError') wrong.push('the storage was not blocked');
  if (!(labels.protective > 0)) wrong.push('the sample was not labelled');
  if (chosen.theme !== 'dark' || chosen.labels || !(chosen.side > 270) || chosen.view !== 'protection') wrong.push('the choices were not made');
  if (['theme', 'labels', 'side', 'view'].some((name) => still[name] !== chosen[name])) wrong.push('a choice did not hold while the page was open');
  if (again.theme !== atStart.theme || again.labels !== atStart.labels || again.side !== atStart.side) wrong.push('a page that keeps nothing did not start as a first visit');
  if (page.errors.length) wrong.push('the page had errors');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// The browser's storage for the site is full: a choice cannot be written.
// It holds while the page is open, nothing breaks, and what was kept
// before stays as it was.
runs.a_storage_with_no_room_left = async ({ chrome, host }) => {
  const page = await chrome.openPage();
  await loaded(page, host.url);
  await press(page, '#status button', 'High contrast');
  // Filled to the last character, as the browser counts them.
  const filled = await page.run(`
    let size = 0;
    for (let piece = 1 << 22; piece >= 1; piece >>= 1) {
      for (;;) {
        try { localStorage.setItem('filler', (localStorage.getItem('filler') || '') + 'x'.repeat(piece)); size += piece; } catch { break; }
      }
    }
    try { localStorage.setItem('one-more', 'x'); return 0; } catch (problem) { return problem.name === 'QuotaExceededError' ? size : 0; }`);
  await loaded(page, host.url, { kept: true });
  const atStart = await choices(page);
  await sample(page);
  const labels = await labelled(page);
  const chosen = await choose(page);
  await close(page);
  await until('the start card', () => onStartCard(page));
  await sample(page);
  const still = await choices(page);
  const written = await page.run(`({ theme: localStorage.getItem('rung.theme'), roles: localStorage.getItem('rung.roles'), side: localStorage.getItem('rung.side'), view: localStorage.getItem('rung.view') })`);
  await loaded(page, host.url, { kept: true });
  const again = await choices(page);
  await page.run(`localStorage.clear(); return true;`);
  await page.close();
  const result = { filled, atStart, labels, chosen, still, written, again, errors: page.errors };
  const wrong = [];
  if (!filled) wrong.push('the storage was not filled');
  if (atStart.theme !== 'hc' || written.theme !== 'hc' || again.theme !== 'hc') wrong.push('the choice made before the storage filled was not kept');
  if (!(labels.protective > 0)) wrong.push('the sample was not labelled');
  if (chosen.theme !== 'dark' || chosen.labels || !(chosen.side > 270) || chosen.view !== 'protection') wrong.push('the choices were not made');
  if (['theme', 'labels', 'side', 'view'].some((name) => still[name] !== chosen[name])) wrong.push('a choice did not hold while the page was open');
  if (page.errors.length) wrong.push('the page had errors');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// ---------------------------------------------------------------- the offline copy

const controlled = (page) => until('the offline copy to take over', () => page.run(`navigator.serviceWorker.ready.then(() => !!navigator.serviceWorker.controller)`).catch(() => false), { within: 60000, every: 250 });
const copies = (page) => page.run(`
  const out = {};
  for (const name of (await caches.keys()).filter((name) => !name.includes('#opened-from-'))) out[name.split('#').pop()] = (await (await caches.open(name)).keys()).length;
  return out;`);
// Opens the address and says what came: the page, or the browser's own error.
async function visit(page, url, within = 30000) {
  const from = Date.now();
  await page.go(url);
  const look = `document.getElementById('start') && !document.getElementById('splash') ? 'page'
    : location.href.startsWith('chrome-error') || (document.readyState === 'complete' && !document.getElementById('status')) ? 'error' : null`;
  const what = await until('the page or an error', () => page.run(look).catch(() => null), { within }).catch(() => 'nothing');
  return { what, ms: Date.now() - from };
}
const builtFiles = (folder) => /const FILES = \[(.*)\];/.exec(readFileSync(join(folder, 'sw.js'), 'utf8'))[1].split(', ').length;

// A copy of the built folder that is another build: one script differs,
// and the offline copy's name with it.
function anotherBuild(folder) {
  const other = mkdtempSync(join(tmpdir(), 'rung-build-'));
  cpSync(folder, other, { recursive: true });
  writeFileSync(join(other, 'shell.js'), `${readFileSync(join(other, 'shell.js'), 'utf8')}\n// another build\n`);
  const worker = readFileSync(join(other, 'sw.js'), 'utf8');
  writeFileSync(join(other, 'sw.js'), worker.replace(/const BUILD = '(\d+)';/, (line, build) => `const BUILD = '${Number(build) + 1}';`));
  return other;
}

// First visit, then no connection, a host that fails, a host that stalls.
runs.the_offline_copy = async ({ chrome }) => {
  const host = await startHost({ '/': built });
  const page = await chrome.openPage();
  const first = await visit(page, host.url);
  await controlled(page);
  const weights = host.served.get(WEIGHTS);
  const firstVisitBytes = [...host.served.values()].reduce((sum, file) => sum + file.bytes, 0);
  const kept = await copies(page);

  await host.down();
  const offline = await visit(page, host.url);
  let offlineLabels = null;
  if (offline.what === 'page') {
    await sample(page);
    offlineLabels = await labelled(page);
  }

  await host.up();
  host.fault = () => ({ status: 503 });
  const failing = await visit(page, host.url);
  host.fault = () => ({ stall: true });
  const stalled = await visit(page, host.url, 60000);
  let stalledSample = null;
  if (stalled.what === 'page') {
    const from = Date.now();
    await sample(page);
    stalledSample = Date.now() - from;
  }
  // The host is well again: a reload asks it, though the page before came from the copy.
  let askedOnReload = 0;
  host.fault = () => { askedOnReload += 1; return null; };
  await visit(page, host.url);
  host.fault = () => null;
  await page.close();
  await host.down();
  const result = { first, weightsFetchedWhole: weights.whole, firstVisitMB: Math.round(firstVisitBytes / 1e5) / 10, kept, offline, offlineLabels, failing, stalled, stalledSampleMs: stalledSample, askedOnReload };
  const wrong = [];
  if (weights.whole !== 1) wrong.push(`the weights were fetched whole ${weights.whole} times on the first visit`);
  if (Object.values(kept)[0] !== builtFiles(built)) wrong.push(`the copy holds ${JSON.stringify(kept)} of ${builtFiles(built)} files`);
  if (offline.what !== 'page' || !(offlineLabels && offlineLabels.protective > 0)) wrong.push('with no connection the page did not open and label the sample');
  if (failing.what !== 'page') wrong.push('with the host answering 503 the page did not open');
  if (stalled.what !== 'page') wrong.push('with the host stalled the page did not open');
  if (stalled.ms < 4000) wrong.push('the stalled host was not waited for');
  if (!askedOnReload) wrong.push('a reload did not ask a host that was well again');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// A new build whose copy cannot be completed: the old copy stays the one
// that is read, and the next visit fetches only what is missing.
runs.an_update_that_fails = async ({ chrome }) => {
  const host = await startHost({ '/': built });
  const page = await chrome.openPage();
  await visit(page, host.url);
  await controlled(page);
  const old = Object.keys(await copies(page))[0];

  const next = anotherBuild(built);
  host.folders = { '/': next };
  // The page gets the WebAssembly; the copy, asking after it, does not.
  let asked = 0;
  host.fault = (path) => (path === '/rung_web_bg.wasm' && (asked += 1) > 1 ? { status: 503 } : null);
  const online = await visit(page, host.url);
  const showsNew = await page.run(`fetch('shell.js').then((r) => r.text()).then((text) => text.includes('another build'))`);
  await until('the new copy to be tried', () => asked > 1, { within: 30000 });
  await sleep(1500);
  const partial = await copies(page);

  await host.down();
  const offline = await visit(page, host.url);
  const offlineIsOld = offline.what === 'page' && !(await page.run(`fetch('shell.js').then((r) => r.text()).then((text) => text.includes('another build'))`));
  let offlineWorks = false;
  if (offline.what === 'page') {
    await sample(page);
    offlineWorks = true;
  }

  await host.up();
  host.fault = () => null;
  host.served.clear();
  await visit(page, host.url);
  await until('the new copy to replace the old', async () => { const now = await copies(page); return !(old in now) && Object.values(now)[0] === builtFiles(next); }, { within: 60000, every: 500 });
  const refetched = [...host.served.entries()].filter(([, file]) => file.whole > 0).map(([path]) => path);
  await host.down();
  const offlineAfter = await visit(page, host.url);
  const offlineIsNew = offlineAfter.what === 'page' && await page.run(`fetch('shell.js').then((r) => r.text()).then((text) => text.includes('another build'))`);
  await page.close();
  rmSync(next, { recursive: true, force: true });
  const result = { online, showsNew, partial, offline, offlineIsOld, offlineWorks, fetchedWholeOnTheNextVisit: refetched, offlineIsNew };
  const wrong = [];
  if (!showsNew) wrong.push('online, the page was not the new build');
  if (!(old in partial)) wrong.push('the old copy went before the new one was complete');
  if (!offlineIsOld || !offlineWorks) wrong.push('with no connection the old copy did not open whole');
  if (refetched.includes(WEIGHTS)) wrong.push('the weights were fetched again though the new copy had them');
  if (!offlineIsNew) wrong.push('after the copy was completed, the page with no connection was not the new build');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// A first visit on which the connection drops while the weights are on
// their way: the page opens files, says its labels stopped, and there is no
// copy to open without a connection. The next visit fetches what is
// missing and no more.
runs.a_first_visit_cut_short = async ({ chrome }) => {
  const host = await startHost({ '/': built });
  const page = await chrome.openPage();
  host.fault = (path) => (path === WEIGHTS ? { cutAfter: 2_000_000 } : null);
  const first = await visit(page, host.url);
  await sample(page);
  const labels = await labelled(page);
  await until('the copy to be tried', () => host.cut >= 2, { within: 30000 });
  await sleep(2000);
  const partial = await copies(page);
  const active = await page.run(`navigator.serviceWorker.getRegistration().then((registration) => !!(registration && registration.active))`);

  await host.down();
  const offline = await visit(page, host.url);
  await host.up();
  host.fault = () => null;
  host.served.clear();
  const second = await visit(page, host.url);
  await controlled(page);
  const whole = [...host.served.entries()].filter(([, file]) => file.whole > 0).map(([path, file]) => `${path} x${file.whole}`);
  await sample(page);
  const secondLabels = await labelled(page);
  await host.down();
  const offlineAfter = await visit(page, host.url);
  await page.close();
  const result = { first, labels, partial, copyActive: active, offline, second, secondLabels, fetchedWholeOnTheSecondVisit: whole, offlineAfter };
  const wrong = [];
  if (first.what !== 'page' || !labels.stopped) wrong.push('the first visit did not open the sample and say its labels stopped');
  if (active) wrong.push('a copy that is not complete took over');
  if (offline.what === 'page') wrong.push('a page opened from a copy that is not complete');
  if (whole.join() !== `${WEIGHTS} x1`) wrong.push(`the second visit fetched whole: ${whole.join(' ')}`);
  if (!(secondLabels.protective > 0)) wrong.push('the second visit did not label the sample');
  if (offlineAfter.what !== 'page') wrong.push('after the second visit the page did not open without a connection');
  if (wrong.length) throw Object.assign(new Error(wrong.join('; ')), { result });
  return result;
};

// ---------------------------------------------------------------- running them

// A run that has not ended in this long is given up, and the next begins.
const LONGEST_RUN_MS = 6 * 60 * 1000;

const chosen = Object.keys(runs).filter((name) => !only || only.includes(name));
const chrome = await startChrome();
const host = await startHost({ '/': built, '/repo/': repo, ...(files ? { '/files/': files } : {}) });
let failed = 0;
for (const name of chosen) {
  host.fault = () => null;
  const from = Date.now();
  try {
    const result = await Promise.race([runs[name]({ chrome, host }), sleep(LONGEST_RUN_MS).then(() => { throw new Error('did not end'); })]);
    console.log(`${result && result.skipped ? 'left out' : 'ok'}  ${name}  ${Math.round((Date.now() - from) / 1000)} s  ${JSON.stringify(result)}`);
  } catch (problem) {
    failed += 1;
    console.log(`FAILED  ${name}  ${Math.round((Date.now() - from) / 1000)} s  ${problem.message}${problem.result ? `  ${JSON.stringify(problem.result)}` : ''}`);
  }
}
await host.down();
await chrome.stop();
process.exit(failed);

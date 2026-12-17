// The channel to the Rust side, in a browser: the commands and events of the
// desktop app's api.js, answered by the same Rust code as WebAssembly in a
// worker (core.js). The build puts this file in place of the desktop's.
//
// What the desktop does with the system's dialogs is done here with the
// browser's: a file is chosen or dropped, read into memory, and handed to
// the core. Nothing is sent anywhere.

import { ask, closeAll, onBusy } from './core.js';
import { chooseFiles, chooseFolder, dropped, fetchedFile, isFileDrag, readFiles, readFolder } from './files.js';
import { labelOpened, labellingClosed, labellingPause } from './labels.js';
import { browserShell, pageIsDrawn, SAMPLE } from './shell.js';

export const EVENTS = { busy: 'rung:busy', opened: 'rung:opened', failed: 'rung:failed', drag: 'rung:drag' };

// What the person chose before (prefs.js) is kept in the browser's storage
// for this address, a word under `rung.<name>`; early.js reads the theme
// from there before the page is painted. A browser that gives the page no
// storage, or has no room left in it, keeps nothing, and the page works.
const kept = {
  read: (name) => { try { return localStorage.getItem(`rung.${name}`); } catch { return null; } },
  keep: (name, word) => { try { localStorage.setItem(`rung.${name}`, word); } catch { /* the choice lasts while the page is open */ } },
};

// What differs between hosts. A browser keeps no list of recent files,
// keeps the person's choices itself, and has a shell of its own around the
// page (shell.js).
export const HOST = { recent: false, browser: browserShell, kept };

const CANCELLED = { kind: 'cancelled' };

// ---------------------------------------------------------------- events

const handlers = new Map();

export function listen(event, handler) {
  handlers.set(event, [...(handlers.get(event) || []), handler]);
}

function tell(event, payload) {
  for (const handler of handlers.get(event) || []) handler(payload);
}

onBusy((line) => tell(EVENTS.busy, line));

// ---------------------------------------------------------------- opening

// Asks the core whether something of this size may be handed over, before
// any of it is read. It answers with a sentence when not.
const admit = (name, files) => ask('admit', { name, files: files.length, bytes: files.reduce((sum, file) => sum + file.size, 0) });

// What `read` opens, with how long it took: from the files being in hand
// to the core's answer, in milliseconds. The page shows it as measured.
async function timed(read) {
  const from = performance.now();
  const opened = await read();
  return { ...opened, took: performance.now() - from };
}

// One file to view, or two to compare. Any other number is the core's to refuse.
function openFiles(files) {
  if (files.length !== 1 && files.length !== 2) return ask('open_files', { files: [] });
  return timed(async () => {
    for (const file of files) await admit(file.name, [file]);
    const held = await readFiles(files);
    return ask('open_files', { files: held }, held.map((file) => file.bytes.buffer));
  });
}

// `folder` is { name, files: [{ path, file }] }.
function openFolder(folder) {
  return timed(async () => {
    await admit(folder.name, folder.files.map((entry) => entry.file));
    const held = await readFolder(folder);
    return ask('open_folder', { name: folder.name, files: held }, held.map((file) => file.bytes.buffer));
  });
}

const TYPES = { pdf: 'application/pdf', html: 'text/html', csv: 'text/csv', xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet' };

// The browser has this long to start a download before its address is let go.
const DOWNLOAD_ADDRESS_KEPT_MS = 10000;

// What the desktop saves through the system's dialog is a download here.
async function saveAsDownload(args) {
  tell(EVENTS.busy, 'Saving');
  const { fileName, bytes } = await ask('save', args);
  const type = TYPES[fileName.split('.').pop()] || 'application/octet-stream';
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  Object.assign(document.createElement('a'), { href: url, download: fileName }).click();
  setTimeout(() => URL.revokeObjectURL(url), DOWNLOAD_ADDRESS_KEPT_MS);
  return fileName;
}

// ---------------------------------------------------------------- opened from the system

// An installed copy of the page (Chrome and Edge on a desktop) is listed by
// the system under "Open with" for the types the manifest names, and the
// files chosen come here. Before the page has asked what to open they are
// kept for its `start`; after that they open as dropped files do. A
// browser without this has no launch queue, and nothing here runs.
let started = false;
let launched = null;

if ('launchQueue' in window && typeof window.launchQueue.setConsumer === 'function') {
  window.launchQueue.setConsumer((launch) => {
    if (!launch.files || !launch.files.length) return;
    const files = Promise.all(launch.files.map((handle) => handle.getFile()));
    if (!started) {
      launched = files;
      return;
    }
    files.then(openFiles).then((opened) => tell(EVENTS.opened, labelOpened(opened)), (problem) => tell(EVENTS.failed, problem));
  });
}

// What the page opens with: what the core says, and a file the system handed over.
async function startWith() {
  const answer = await ask('start');
  started = true;
  if (!launched) return answer;
  try {
    return { ...answer, opened: labelOpened(await openFiles(await launched)) };
  } catch (problem) {
    return { ...answer, problem: String(problem) };
  } finally {
    launched = null;
  }
}

// The commands that are done differently in a browser. Every other command
// goes to the core as it is.
const OWN = {
  start: startWith,
  open_file: async () => { const files = await chooseFiles(false); return files ? openFiles(files) : CANCELLED; },
  compare_files: async () => { const files = await chooseFiles(true); return files ? openFiles(files) : CANCELLED; },
  open_folder: async () => { const folder = await chooseFolder(); return folder ? openFolder(folder) : CANCELLED; },
  // The sample is a file like any other, fetched from beside the page.
  open_sample: async () => openFiles([await fetchedFile(SAMPLE.url, SAMPLE.name)]),
  open_listed: (args) => timed(() => ask('open_listed', args)),
  save: saveAsDownload,
  // A folder listing is closed in the core. Closing everything ends the
  // core's worker, which is what gives the memory back to the browser.
  close: async ({ listing } = {}) => {
    if (listing != null) return ask('close', { listing });
    labellingClosed();
    closeAll();
    return null;
  },
  print_page: async () => { window.print(); return null; },
  // The desktop holds these answers back a moment while tags are being
  // labelled; here the wait is for the workers.
  roles: async ({ doc, wait }) => { if (wait) await labellingPause('doc', doc); return ask('roles', { doc }); },
  compare_roles: async ({ comparison, wait, anyway }) => { if (wait) await labellingPause('comparison', comparison); return ask('compare_roles', { comparison, anyway }); },
  // The desktop's self-check listens for this; here it ends the splash.
  page_ready: async () => { pageIsDrawn(); return null; },
};

// The commands whose answer is something newly opened, to be labelled.
const OPENING = new Set(['open_file', 'compare_files', 'open_folder', 'open_sample', 'open_listed', 'swap_sides']);

export function call(command, args = {}) {
  const answer = OWN[command] ? OWN[command](args) : ask(command, args);
  return OPENING.has(command) ? answer.then(labelOpened) : answer;
}

// ---------------------------------------------------------------- dropping

// Enter and leave come once for every element the files pass over.
let over = 0;

window.addEventListener('dragenter', (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
  over += 1;
  tell(EVENTS.drag, true);
});

window.addEventListener('dragover', (event) => {
  if (isFileDrag(event)) event.preventDefault();
});

window.addEventListener('dragleave', (event) => {
  if (!isFileDrag(event)) return;
  over = Math.max(0, over - 1);
  if (!over) tell(EVENTS.drag, false);
});

window.addEventListener('drop', (event) => {
  if (!isFileDrag(event)) return;
  event.preventDefault();
  over = 0;
  tell(EVENTS.drag, false);
  dropped(event.dataTransfer, admit)
    .then((given) => (given.folder ? openFolder(given.folder) : openFiles(given.files)))
    .then((opened) => tell(EVENTS.opened, labelOpened(opened)), (problem) => tell(EVENTS.failed, problem));
});

// Tag roles in a browser. The model runs in workers (label-worker.js), each
// with its own instance of the WebAssembly and its own copy of the weights,
// so the page stays free and a large program is spread over the processors.
//
// The core hands out a file's cards (`role_cards`). They are dealt to the
// workers a few at a time, and what the model points out goes back to the
// core after each deal (`role_answers`), so the page finds the marks there
// in batches while the rest are worked on. The weights and their settings
// are two static files beside the page.
//
// A file opens the same whatever happens here. A build without weights
// settles every file on no model (`roles_none`). A file with no tag to put
// to the model settles on the model all the same, with none read. Weights
// that do not
// arrive, or workers that stop, settle the file being labelled on
// `roles_stopped`, which the page shows; the next file starts afresh, with
// a new fetch and new workers. A worker that stops is ended and another
// takes its cards, a few times for one file and no more. Workers nobody
// has used for a while are ended, and with them the memory they hold.

import { ask, wasmModule } from './core.js';

const WEIGHTS = new URL('roles/tag-roles.safetensors', import.meta.url);
const SETTINGS = new URL('roles/tag-roles.json', import.meta.url);

// Cards dealt to a worker at a time.
const DEAL = 8;
// Every processor but one, which is left to the page; and no more than
// this, as each worker holds the model in memory.
const MOST_WORKERS = 8;
const WORKERS = Math.max(1, Math.min((navigator.hardwareConcurrency || 2) - 1, MOST_WORKERS));
// The longest an answer is held back while tags are being labelled, as on
// the desktop.
const LONGEST_WAIT_MS = 1500;
// A worker that has not loaded the model, or answered a deal, in this long
// has stopped. A deal takes about a second on a laptop.
const WORKER_ANSWER_MS = 60000;
// How many times, for one file, a worker that stopped is replaced.
const MOST_REPLACEMENTS = 3;
// Workers left unused this long are ended.
const IDLE_MS = 30000;

// ---------------------------------------------------------------- the model

// What every worker is made from: null for a build without weights.
// Fetched once it is first wanted, and again after a fetch that failed.
let source = null;

// The body of a file beside the page, or null when the host has no such file.
async function fetched(url, read) {
  const response = await fetch(url);
  if (response.status === 404 || response.status === 410) return null;
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
  return read(response);
}

async function fetchModel() {
  const [module, weights, settings] = await Promise.all([
    wasmModule, fetched(WEIGHTS, (response) => response.arrayBuffer()), fetched(SETTINGS, (response) => response.text())]);
  return weights && settings ? { module, weights, settings } : null;
}

function model() {
  if (!source) {
    const fetching = fetchModel();
    source = fetching;
    fetching.catch(() => { if (source === fetching) source = null; });
  }
  return source;
}

// Starts fetching the model, unless that is under way or done. Settles when
// the model is in hand or it is known that there is none for now.
export function modelFetched() {
  return model().then(() => {}, () => {});
}

// ---------------------------------------------------------------- the workers

// One worker. `loaded` settles on the model's name and note once the model
// is in it; `answers(cards)` puts cards to it; `end()` ends it; `running()`
// says whether it has not ended. A worker
// answers one request at a time. One that reports a problem, breaks or
// does not answer in time is ended, and what was asked of it is rejected.
function startWorker(made) {
  const worker = new Worker(new URL('label-worker.js', import.meta.url), { type: 'module' });
  let asked = null;   // the request under way: { resolve, reject, timer }
  let ended = false;

  const end = (problem = 'ended') => {
    if (ended) return;
    ended = true;
    worker.terminate();
    if (asked) {
      clearTimeout(asked.timer);
      asked.reject(problem);
      asked = null;
    }
  };
  const request = (message) => new Promise((resolve, reject) => {
    if (ended) {
      reject('ended');
      return;
    }
    asked = { resolve, reject, timer: setTimeout(() => end('no answer'), WORKER_ANSWER_MS) };
    try {
      worker.postMessage(message);
    } catch (problem) {
      end(String(problem));
    }
  });
  worker.onmessage = ({ data: { value, problem } }) => {
    if (!asked) return;
    if (problem !== undefined) {
      end(problem);
      return;
    }
    clearTimeout(asked.timer);
    const { resolve } = asked;
    asked = null;
    resolve(value);
  };
  worker.onerror = (event) => end(event.message || 'error');
  worker.onmessageerror = () => end('unreadable answer');

  const loaded = request({ load: made });
  return { loaded, answers: (cards) => request({ cards }), end, running: () => !ended };
}

// Loaded workers nobody is using, kept for the next file for a while.
const idle = [];
let idleTimer = null;

function endIdleWorkers() {
  for (const worker of idle.splice(0)) worker.end();
}

// An idle worker for the next file. One that broke while it was idle is
// passed over.
function idleWorker() {
  while (idle.length) {
    const worker = idle.pop();
    if (worker.running()) return worker;
  }
  return null;
}

function keepForAWhile(worker) {
  idle.push(worker);
  clearTimeout(idleTimer);
  idleTimer = setTimeout(endIdleWorkers, IDLE_MS);
}

// What a loaded worker says of the model, for a file that has no card to
// deal: its name, and the note there is to it.
async function modelInfo(made) {
  const worker = idleWorker() || startWorker(made);
  try {
    const info = await worker.loaded;
    keepForAWhile(worker);
    return info;
  } catch (problem) {
    worker.end();
    throw problem;
  }
}

// ---------------------------------------------------------------- one file

// The file the cards belong to was closed: nothing more is done for it.
const CLOSED = Symbol('closed');

// One place at the table: takes deals until none are left, with a worker
// of its own. A worker that stops is replaced and its deal dealt again,
// as long as the file has replacements left.
async function seat(job) {
  let worker = null;
  try {
    while (job.deals.length) {
      const deal = job.deals.shift();
      let answers = null;
      try {
        worker = worker || idleWorker() || startWorker(job.made);
        job.info = await worker.loaded;
        answers = await worker.answers(deal);
      } catch (problem) {
        if (worker) worker.end();
        worker = null;
        if (job.replacements === 0) throw problem;
        job.replacements -= 1;
        job.deals.unshift(deal);
        continue;
      }
      job.done += deal.length;
      job.labelled += answers.labelled;
      await ask('role_answers', { doc: job.doc, done: job.done, total: job.total, shown: answers.shown }).catch(() => { throw CLOSED; });
    }
  } finally {
    if (worker) keepForAWhile(worker);
  }
}

// Labels one open file, unless it is labelled already. Ends early when the
// file is closed: the core then refuses what is sent to it.
async function label(doc) {
  const cards = await ask('role_cards', { doc });
  if (!cards) return;
  let made = null;
  try {
    made = await model();
  } catch {
    await ask('roles_stopped', { doc });
    return;
  }
  if (!made) {
    await ask('roles_none', { doc });
    return;
  }
  const deals = [];
  for (let at = 0; at < cards.length; at += DEAL) deals.push(cards.slice(at, at + DEAL));
  const job = { doc, made, deals, total: cards.length, done: 0, labelled: 0, replacements: MOST_REPLACEMENTS, info: null };
  // No tag of the file is one the model reads: the model is there, and read none.
  if (!deals.length) job.info = await modelInfo(made).catch(() => null);
  const seats = Array.from({ length: Math.min(deals.length, WORKERS) }, () => seat(job).catch((problem) => {
    // What this seat could not do is not handed to the others.
    job.deals.length = 0;
    throw problem;
  }));
  const ends = await Promise.allSettled(seats);
  const failed = ends.find((end) => end.status === 'rejected');
  if (!failed && job.info) await ask('roles_done', { doc, model: job.info.model, note: job.info.note, labelled: job.labelled });
  else if (!failed || failed.reason !== CLOSED) await ask('roles_stopped', { doc });
}

// ---------------------------------------------------------------- what is open

// Files are labelled one after another.
let last = Promise.resolve();
// When the labelling of what is open settles: 'doc:7' or 'comparison:9' ->
// promise. It holds what the page has open and nothing else.
const settles = new Map();

// Keeps the entries of the files and the comparison still open.
function forget(keep) {
  for (const key of [...settles.keys()]) if (!keep(key)) settles.delete(key);
}

// Starts labelling what a command just opened, and passes it on.
export function labelOpened(opened) {
  const docs = opened.kind === 'document' ? [opened.document.id]
    : opened.kind === 'comparison' ? [opened.comparison.old.doc, opened.comparison.new.doc] : [];
  // A file takes the place of the file before it, a comparison that of
  // the comparison before it and its two files.
  const replaced = new Set([...settles.keys()].filter((key) => settles.get(key).kind === opened.kind));
  forget((key) => !replaced.has(key));
  for (const doc of docs) {
    last = last.then(() => label(doc)).catch(() => {});
    settles.set(`doc:${doc}`, { kind: opened.kind, settled: last });
  }
  if (opened.kind === 'comparison') settles.set(`comparison:${opened.comparison.id}`, { kind: opened.kind, settled: last });
  return opened;
}

// Everything was closed.
export function labellingClosed() {
  forget(() => false);
}

// Waits until the labelling of a file (`kind` is 'doc') or of both sides of
// a comparison settles, though not longer than LONGEST_WAIT_MS: the page
// asks, waits here and asks again, and so takes the marks a batch at a time.
export function labellingPause(kind, id) {
  const pause = new Promise((resolve) => { setTimeout(resolve, LONGEST_WAIT_MS); });
  const open = settles.get(`${kind}:${id}`);
  return open ? Promise.race([open.settled, pause]) : pause;
}

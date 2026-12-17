// The page's side of the core: the Rust code, as WebAssembly, in a worker
// of its own (core-worker.js), so that reading a large file does not hold
// the page up.

// The WebAssembly, fetched and compiled once. The core's worker and the
// labelling workers are each given this module to make their own instance
// of. It is compiled from the bytes, so the host need not serve it under
// any particular type.
export const wasmModule = fetch(new URL('rung_web_bg.wasm', import.meta.url))
  .then((response) => {
    if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
    return response.arrayBuffer();
  })
  .then((bytes) => WebAssembly.compile(bytes));

// The longest the worker may go without a word while something is asked
// of it. Reading the largest file it takes, or printing every routine of
// one, is a few minutes' work; after this long it has stopped.
const LONGEST_SILENCE_MS = 10 * 60 * 1000;
const NO_ANSWER = 'Rung stopped answering. What was open has to be opened again.';
// What a request gets when everything was closed before it was answered.
const CLOSED = 'That file is no longer open.';

let busyHandler = () => {};

// `handler(line)` is called before a read that may take a while.
export function onBusy(handler) {
  busyHandler = handler;
}

// The worker, once it has been given the module: a promise, so that what
// is asked meanwhile reaches it afterwards and in order.
let ready = null;
let nextId = 1;
const waiting = new Map();   // request id -> { resolve, reject }
let silence = null;          // the timer that runs while anything is waiting

function settle({ id, value, problem }) {
  const request = waiting.get(id);
  if (!request) return;
  waiting.delete(id);
  if (!waiting.size) clearTimeout(silence);
  if (problem === undefined) request.resolve(value);
  else request.reject(problem);
}

// Ends the worker, and with it everything that was open: the memory of a
// WebAssembly instance goes back to the browser only with the instance.
// Everything still asked for gets `problem`, and the next request starts a
// new worker.
function end(worker, problem) {
  worker.terminate();
  if (ready && ready.worker === worker) ready = null;
  for (const id of [...waiting.keys()]) settle({ id, problem });
}

// The worker has been heard from, or something new is asked of it.
function heard(worker) {
  clearTimeout(silence);
  if (waiting.size) silence = setTimeout(() => end(worker, NO_ANSWER), LONGEST_SILENCE_MS);
}

function start() {
  const worker = new Worker(new URL('core-worker.js', import.meta.url), { type: 'module' });
  worker.onmessage = ({ data }) => {
    heard(worker);
    if (data.busy !== undefined) busyHandler(data.busy);
    // The WebAssembly stopped: what was open went with it.
    else if (data.stopped) end(worker, data.problem);
    else settle(data);
  };
  worker.onerror = (event) => end(worker, event.message || 'error');
  worker.onmessageerror = () => end(worker, NO_ANSWER);
  const booted = wasmModule
    .then((module) => worker.postMessage({ module }), (error) => worker.postMessage({ failed: String(error) }))
    .then(() => worker);
  return { worker, booted };
}

// Asks the core to run a command. `transfer` lists the buffers in `args` to
// hand over rather than copy.
export function ask(command, args = {}, transfer = []) {
  ready = ready || start();
  const { worker, booted } = ready;
  return new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject });
    // The wait starts with the first thing asked; after that only the
    // worker's own words put it off.
    if (waiting.size === 1) heard(worker);
    // A request that cannot be handed over is answered here, not left waiting.
    booted.then(() => worker.postMessage({ id, command, args }, transfer)).catch((problem) => settle({ id, problem: String(problem) }));
  });
}

// Closes everything that is open and gives its memory back.
export function closeAll() {
  if (ready) end(ready.worker, CLOSED);
}

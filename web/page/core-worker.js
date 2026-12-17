// The core's worker: one instance of the WebAssembly and, in it, what the
// page has open. It answers one request at a time, in the order asked.

import init, { Core, Given } from './rung_web.js';

const OPENING = new Set(['open_files', 'open_folder', 'open_listed']);

// Set by the first message, which brings the compiled WebAssembly: the
// core, and the sentences for a request during which the WebAssembly
// stopped.
let booted = null;

async function boot({ module, failed }) {
  if (failed) throw new Error(failed);
  await init({ module_or_path: module });
  const core = new Core({ busy: (line) => self.postMessage({ busy: line }) });
  const sentence = (what) => JSON.parse(core.call('stopped', JSON.stringify({ what })));
  return { core, stoppedReading: sentence('reading the file'), stoppedLooking: sentence('looking at the file') };
}

// The files of a request, copied into the WebAssembly's memory.
function given(files) {
  const all = new Given();
  for (const file of files) all.add(file.name ?? file.path, file.modified, file.bytes);
  return all;
}

// A file to keep, out of the WebAssembly's memory: its name and its bytes.
function saved(core, { what, clock }) {
  const made = core.save(JSON.stringify(what), JSON.stringify(clock));
  try {
    return { fileName: made.fileName, bytes: made.take() };
  } finally {
    made.free();
  }
}

// The answer to a request, and the buffers in it to hand over rather than copy.
function run(core, command, args) {
  if (command === 'save') {
    const file = saved(core, args);
    return [file, [file.bytes.buffer]];
  }
  const text = command === 'open_files' ? core.open_files(given(args.files))
    : command === 'open_folder' ? core.open_folder(args.name, given(args.files))
    : core.call(command, JSON.stringify(args));
  return [JSON.parse(text), []];
}

function answer({ core, stoppedReading, stoppedLooking }, { id, command, args }) {
  try {
    const [value, transfer] = run(core, command, args);
    self.postMessage({ id, value }, transfer);
  } catch (problem) {
    // The Rust side refuses with a sentence. Anything else is the
    // WebAssembly itself stopping, which it does not come back from.
    if (typeof problem === 'string') self.postMessage({ id, problem });
    else self.postMessage({ stopped: true, problem: OPENING.has(command) ? stoppedReading : stoppedLooking });
  }
}

self.onmessage = ({ data }) => {
  if (!booted) {
    booted = boot(data);
    return;
  }
  booted.then((ready) => answer(ready, data), (error) => self.postMessage({ stopped: true, problem: String(error.message || error) }));
};

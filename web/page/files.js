// The files a person chooses or drops, read into memory. This is the only
// way a file reaches the page, and from here it goes only to the core.

export const isFileDrag = (event) => !!event.dataTransfer && [...event.dataTransfer.types].includes('Files');

// Shows the browser's own dialog. Gives the files chosen, or null when the
// dialog was closed.
function choose(attributes) {
  return new Promise((resolve) => {
    const input = Object.assign(document.createElement('input'), { type: 'file', ...attributes });
    input.addEventListener('change', () => resolve([...input.files]));
    input.addEventListener('cancel', () => resolve(null));
    input.click();
  });
}

export const chooseFiles = (multiple) => choose({ multiple });

// Gives { name, files: [{ path, file }] } with each path below the folder,
// or null when the dialog was closed or the folder is empty.
export async function chooseFolder() {
  const files = await choose({ webkitdirectory: true });
  if (!files || !files.length) return null;
  const below = (file) => file.webkitRelativePath.split('/').slice(1).join('/');
  return { name: files[0].webkitRelativePath.split('/')[0], files: files.map((file) => ({ path: below(file), file })) };
}

// A file served beside the page, as if it had been chosen.
export async function fetchedFile(url, name) {
  const response = await fetch(url);
  // A sentence, as the core's refusals are.
  if (!response.ok) throw `${name}: ${response.status} ${response.statusText}`;
  // Nobody changed this copy at any time worth telling: it carries no time.
  return new File([await response.blob()], name, { lastModified: 0 });
}

const bytesOf = async (file) => new Uint8Array(await file.arrayBuffer());

export function readFiles(files) {
  return Promise.all(files.map(async (file) => ({ name: file.name, modified: file.lastModified || undefined, bytes: await bytesOf(file) })));
}

export function readFolder(folder) {
  return Promise.all(folder.files.map(async ({ path, file }) => ({ path, bytes: await bytesOf(file) })));
}

// ---------------------------------------------------------------- a drop

// How many files are found between two askings of whether to go on.
const ASK_EVERY = 1000;

const fileOf = (entry) => new Promise((resolve, reject) => entry.file(resolve, reject));

// A directory gives its entries a batch at a time, until an empty batch.
async function entriesOf(directory) {
  const reader = directory.createReader();
  const all = [];
  for (;;) {
    const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
    if (!batch.length) return all;
    all.push(...batch);
  }
}

// Every file below a dropped folder. `admit(name, files)` is asked as the
// count grows and rejects when the folder is too much to take.
async function walk(root, admit) {
  const found = [];
  const pending = [[root, '']];
  let asked = 0;
  while (pending.length) {
    const [directory, prefix] = pending.pop();
    for (const entry of await entriesOf(directory)) {
      if (entry.isDirectory) pending.push([entry, `${prefix}${entry.name}/`]);
      else found.push({ path: prefix + entry.name, file: await fileOf(entry) });
    }
    if (found.length - asked >= ASK_EVERY) {
      asked = found.length;
      await admit(root.name, found.map((entry) => entry.file));
    }
  }
  return found;
}

// What was dropped: { folder } for one folder, { files } for anything else.
// Everything is taken from the drop before the first wait: its content is
// gone once its event has been handled.
export async function dropped(dataTransfer, admit) {
  const taken = [...dataTransfer.items].filter((item) => item.kind === 'file')
    .map((item) => ({ entry: item.webkitGetAsEntry ? item.webkitGetAsEntry() : null, file: item.getAsFile() }));
  const isFolder = ({ entry }) => !!entry && entry.isDirectory;
  if (taken.length === 1 && isFolder(taken[0])) {
    return { folder: { name: taken[0].entry.name, files: await walk(taken[0].entry, admit) } };
  }
  // A folder among several things is not one file or two: no files, which the core refuses.
  if (taken.some((thing) => isFolder(thing) || !thing.file)) return { files: [] };
  return { files: taken.map((thing) => thing.file) };
}

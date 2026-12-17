// Keeps a copy of the folder so that the page opens with no connection.
//
// Online, every file comes from the host as if this were not here, so a
// new build shows the first time the page is loaded. The copy is read
// when the host cannot be reached, answers with a server error, or has
// not answered in HOST_WAIT_MS; a page that was opened from the copy takes
// the rest of its files from the copy too, so it is of one build.
//
// The copy is of one build, whole: `build.sh` writes the build's name and
// its list of files below, a new build is a new copy, and the old one goes
// when the new one is complete. Until then the old copy is the one read.
// A copy that could not be completed (the connection dropped, the host
// answered with an error) keeps the files it has, and the next visit
// fetches only the ones still missing.

const BUILD = '__BUILD__';
const FILES = [__FILES__];

const PREFIX = `${self.registration.scope}#`;
const COPY = PREFIX + BUILD;
// How long the host has to start answering before the copy is used.
const HOST_WAIT_MS = 5000;

// Puts one file of the build into the copy, unless it is there already.
// The host is asked whether what the browser holds is current, so a file
// the page has just fetched is not downloaded a second time where the
// host can say so.
async function copyFile(copy, file) {
  if (await copy.match(file)) return;
  const response = await fetch(new Request(file, { cache: 'no-cache' }));
  if (!response.ok) throw new Error(`${file}: ${response.status}`);
  await copy.put(file, response);
}

self.addEventListener('install', (event) => {
  event.waitUntil(caches.open(COPY)
    .then((copy) => Promise.all(FILES.map((file) => copyFile(copy, file))))
    .then(() => self.skipWaiting()));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(caches.keys()
    .then((names) => Promise.all(names.filter((name) => name.startsWith(PREFIX) && name !== COPY && name !== OPENED).map((name) => caches.delete(name))))
    .then(() => self.clients.claim()));
});

// The pages opened from the copy, and their workers, are written down by
// the browser's name for each, in a store of their own beside the copy: the
// browser stops and starts this script as it likes, and what is written
// here outlasts that. A new build's copy starts the list afresh.
const OPENED = `${PREFIX}opened-from-${BUILD}`;
const openedName = (clientId) => `${self.registration.scope}opened-from-copy/${clientId}`;

async function openedFromCopy(clientId) {
  if (!clientId) return false;
  const opened = await caches.open(OPENED);
  return !!(await opened.match(openedName(clientId)));
}

// Writes down the page or worker this request starts, and strikes out the
// ones that are gone.
async function startsFromCopy(event) {
  if (!event.resultingClientId) return;
  const opened = await caches.open(OPENED);
  await opened.put(openedName(event.resultingClientId), new Response(''));
  if (event.request.mode !== 'navigate') return;
  const here = new Set((await self.clients.matchAll({ includeUncontrolled: true, type: 'all' })).map((client) => openedName(client.id)));
  here.add(openedName(event.resultingClientId));
  for (const written of await opened.keys()) if (!here.has(written.url)) await opened.delete(written);
}

async function copied(request) {
  const copy = await caches.open(COPY);
  return copy.match(request, { ignoreSearch: true });
}

// The host's answer, or the copy's when the host cannot be reached, fails,
// or takes too long to start answering; a host that took too long is no
// longer waited for, so the connection is free for the next request.
async function hostFirst(event) {
  const stored = await copied(event.request);
  // Nothing to fall back on: the host's answer is the only one there is.
  if (!stored) return fetch(event.request);
  const waiting = new AbortController();
  const timer = setTimeout(() => waiting.abort(), HOST_WAIT_MS);
  const answer = await fetch(event.request, { signal: waiting.signal }).then((response) => (response.status >= 500 ? null : response), () => null);
  clearTimeout(timer);
  if (answer) return answer;
  await startsFromCopy(event);
  return stored;
}

// A file for a page that was opened from the copy: the copy's.
async function copyFirst(event) {
  await startsFromCopy(event);
  return (await copied(event.request)) || fetch(event.request);
}

// Opening or reloading the page asks the host again. Everything else a
// page asks for comes from where the page itself came from.
async function answer(event) {
  const fromCopy = event.request.mode !== 'navigate' && await openedFromCopy(event.clientId);
  return fromCopy ? copyFirst(event) : hostFirst(event);
}

self.addEventListener('fetch', (event) => {
  if (event.request.method === 'GET') event.respondWith(answer(event));
});

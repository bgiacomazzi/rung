// What the page has around it in a browser tab and not in the desktop
// app's window: a start card while nothing is open, a link to the desktop
// app in the workspace, the tab's title, and what a browser
// needs to install the page as an app and open it offline.

import { h, add } from './dom.js';
import { HEADLINE, FORMATS, dropLines } from './welcome.js';
import { modelFetched } from './labels.js';

// The site this folder is served under, and where it offers the desktop app.
const SITE = '../';
const DESKTOP = '../#download';
// Where the source is published; no link is shown until there is one.
const SOURCE = '';

// The program beside the page that opens in a click (web/sample).
export const SAMPLE = { name: 'Reclaim_Line.L5X', detail: 'Rockwell L5X · 23 kB', url: new URL('sample/Reclaim_Line.L5X', import.meta.url) };

// What the link to the desktop app reads, wherever it is shown.
const GET_DESKTOP = 'Get the desktop app';

// The splash is in index.html from the first paint. It stays until the page
// has drawn what the engine answered and the model is in hand, which is all
// of the wait on a first visit. When both were already kept by the browser
// that is over before the splash has been seen, so it stays this long from
// the start of the load regardless.
const SPLASH_AT_LEAST_MS = 650;
// On a slow line the card does not wait for the model longer than this from
// the start of the load; the model goes on loading behind it.
const MODEL_AT_MOST_MS = 4000;
const SPLASH_FADE_MS = 200;   // as in web.css
// The splash is taken out of the page this long after its fade has ended.
const SPLASH_GONE_AFTER_MS = 50;

let drawn = () => {};
const pageDrawn = new Promise((resolve) => { drawn = resolve; });
// The page says so when it has drawn its first state, whether or not the engine started.
export const pageIsDrawn = () => drawn();

// Settles when `ms` have passed since the load began.
const sinceLoad = (ms) => new Promise((resolve) => { setTimeout(resolve, Math.max(0, ms - performance.now())); });

async function endSplash() {
  const splash = document.getElementById('splash');
  if (!splash) return;
  await Promise.all([pageDrawn, Promise.race([modelFetched(), sinceLoad(MODEL_AT_MOST_MS)]), sinceLoad(SPLASH_AT_LEAST_MS)]);
  splash.classList.add('gone');
  setTimeout(() => splash.remove(), SPLASH_FADE_MS + SPLASH_GONE_AFTER_MS);
}

const mark = () => h('img', { src: 'icon.svg', alt: '' });
const outside = (label, href) => h('a', { href }, label);

function startCard(app, version, busy) {
  const button = (label, run, primary) => h('button', { type: 'button', class: 'btn' + (primary ? ' pri' : ''), on: { click: run } }, label);
  return h('div', { id: 'start' },
    h('div', { class: 'card' },
      h('div', { class: 'name' }, h('a', { href: SITE }, mark(), 'Rung'), version),
      h('h1', null, HEADLINE),
      h('div', { class: 'target' },
        h('div', null, dropLines()),
        h('div', { class: 'acts' },
          button('Open a file…', () => app.openFile(), true),
          button('Open a folder…', () => app.openFolder()),
          button('Compare two files…', () => app.compareFiles())),
        busy),
      h('div', { class: 'formats' }, FORMATS.map((format) => h('span', { class: 'chip' }, format))),
      h('button', { type: 'button', class: 'sample', on: { click: () => app.openWith('open_sample') } },
        h('span', { class: 'dim' }, 'Sample'), h('b', null, SAMPLE.name), h('span', { class: 'dim' }, SAMPLE.detail)),
      h('div', { class: 'foot' },
        outside(GET_DESKTOP, DESKTOP),
        SOURCE ? outside('Source', SOURCE) : null)));
}

// The colour a browser gives the window's own frame: the theme's.
function frameColour() {
  let meta = document.querySelector('meta[name="theme-color"]');
  if (!meta) meta = document.head.appendChild(h('meta', { name: 'theme-color' }));
  meta.setAttribute('content', getComputedStyle(document.body).getPropertyValue('--page').trim());
}

export function browserShell(app) {
  const version = h('span', { class: 'dim' });
  const busy = h('div', { class: 'busy' });
  const card = startCard(app, version, busy);
  const identity = h('div', { id: 'ident' }, outside(GET_DESKTOP, DESKTOP));
  add(document.body, card);
  add(document.getElementById('mainw'), identity);
  endSplash();
  // The offline copy is made once the page has what it needs itself, so
  // that the two do not fetch the same files side by side.
  if ('serviceWorker' in navigator) {
    modelFetched().then(() => navigator.serviceWorker.register(new URL('sw.js', import.meta.url))).catch(() => {});
  }

  // `open`: something is open. `title`: its name. `busy`: the line for a read that is under way.
  function show({ open, title, busy: line, version: release }) {
    document.body.classList.toggle('start', !open);
    card.hidden = open;
    document.title = title ? `${title} - Rung` : 'Rung';
    version.textContent = release;
    busy.textContent = line || '';
    busy.hidden = !line;
    frameColour();
  }

  return { show };
}

// The command palette: commands, routines, and whatever search finds.

import { $, h, add, clear } from './dom.js';
import { call } from './api.js';

const MAX_ITEMS = 12;
const MAX_LOCAL = 8;
const SEARCH_DELAY_MS = 120;

export function createPalette(app) {
  const overlay = $('pal');
  const input = $('palq');
  const list = $('pall');
  let items = [];
  let active = 0;
  let timer = null;
  let token = 0;

  function draw() {
    clear(list);
    items.forEach((item, index) => {
      add(list, h('div', {
        id: `pall-${index}`, class: 'pi' + (index === active ? ' on' : ''), role: 'option', 'aria-selected': index === active ? 'true' : 'false',
        on: { click: () => run(index) },
      }, h('span', { class: 'lb' }, item.label), h('span', { class: 'r' }, item.right)));
    });
    // The focus stays in the box; this says which item the arrow keys are on.
    if (items.length) input.setAttribute('aria-activedescendant', `pall-${active}`);
    else input.removeAttribute('aria-activedescendant');
    const on = list.querySelector('.pi.on');
    if (on) on.scrollIntoView({ block: 'nearest' });
  }

  function local(query) {
    // With nothing typed the commands are listed; typing finds routines too.
    if (!query) return app.commands();
    const all = [...app.routineItems(), ...app.commands()];
    return all.filter((item) => `${item.label} ${item.right}`.toLowerCase().includes(query));
  }

  function refresh() {
    const query = input.value.trim().toLowerCase();
    const found = local(query);
    items = found.slice(0, query ? MAX_LOCAL : MAX_ITEMS);
    active = 0;
    draw();
    clearTimeout(timer);
    const doc = app.state.doc;
    const mine = ++token;
    if (!doc || query.length < 2) return Promise.resolve();
    return new Promise((resolve) => {
      timer = setTimeout(() => {
        call('search', { doc: doc.id, query, limit: MAX_ITEMS }).then((hits) => {
          if (mine !== token) return;
          const known = new Set(items.map((item) => item.label));
          for (const hit of hits) {
            if (items.length >= MAX_ITEMS) break;
            if (hit.kind === 'name' && known.has(hit.text)) continue;
            if (!hit.tag && !hit.target) continue;
            items.push({
              label: hit.text,
              right: [hit.kind, hit.detail, hit.place].filter(Boolean).join(' · '),
              run: () => (hit.tag ? app.showXref(hit.tag, null, true) : app.openTarget(hit.target)),
            });
          }
          draw();
        }, () => {}).then(resolve);
      }, SEARCH_DELAY_MS);
    });
  }

  function close() {
    overlay.classList.remove('on');
    clearTimeout(timer);
    token++;
  }

  function run(index) {
    const item = items[index];
    close();
    if (item) item.run();
  }

  function open(text) {
    overlay.classList.add('on');
    input.value = text || '';
    refresh();
    setTimeout(() => input.focus(), 0);
  }

  input.addEventListener('input', refresh);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown') { active = Math.min(active + 1, items.length - 1); draw(); event.preventDefault(); }
    else if (event.key === 'ArrowUp') { active = Math.max(active - 1, 0); draw(); event.preventDefault(); }
    else if (event.key === 'Enter') run(active);
    else if (event.key === 'Escape') close();
  });
  overlay.addEventListener('mousedown', (event) => { if (event.target === overlay) close(); });

  return {
    open, close,
    isOpen: () => overlay.classList.contains('on'),
    // For the self-check: type, wait for search, say what is listed.
    type: (text) => { input.value = text; return refresh().then(() => items.map((item) => item.label)); },
  };
}

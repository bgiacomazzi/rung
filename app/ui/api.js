// The channel to the Rust side: the commands in src/commands.rs and the
// four events it sends. Nothing else leaves or enters the page.

const tauri = window.__TAURI__;

export function call(command, args) {
  return tauri.core.invoke(command, args || {});
}

export function listen(event, handler) {
  return tauri.event.listen(event, (message) => handler(message.payload));
}

export const EVENTS = { busy: 'rung:busy', opened: 'rung:opened', failed: 'rung:failed', drag: 'rung:drag' };

// What the person chose before (prefs.js), as the Rust side kept it in the
// app's settings file (src/preferences.rs): it writes the words into the
// page before any script of the page runs, and is told each new one.
const kept = {
  read: (name) => (window.__RUNG_KEPT__ || {})[name] ?? null,
  keep: (name, word) => { call('keep_preference', { name, word }).catch(() => {}); },
};

// What differs between hosts. The web build, which puts its own api.js in
// place of this one, keeps no list of recent files, keeps the person's
// choices in the browser, and gives `browser`: what a page has around it in
// a browser tab.
export const HOST = { recent: true, browser: null, kept };

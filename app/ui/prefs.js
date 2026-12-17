// What a person chooses and finds again the next time: the theme, whether
// AI labels show, the side bar's width, the layout of a change, the view
// that was open.
//
// Each choice is a short word kept under a name, and this is the one place
// they are read and written. Where they are kept is the host's (`HOST.kept`
// in api.js): the app's settings file on the desktop, the browser's storage
// for this address in a browser. The names are the ones listed in
// src/preferences.rs, which keeps no other.
//
// A word is asked for once. One that cannot be kept (a browser whose
// storage is blocked or full) is the choice for as long as the page is open.

import { HOST } from './api.js';

const words = new Map();   // name -> the word chosen, or null when there is none

function read(name) {
  if (!words.has(name)) words.set(name, HOST.kept.read(name));
  return words.get(name);
}

function keep(name, word) {
  words.set(name, word);
  HOST.kept.keep(name, word);
}

// A choice among `known` words: `usual` until another is chosen, and when
// what was kept is not a word this build knows.
export function oneOf(name, known, usual) {
  return {
    get: () => (known.includes(read(name)) ? read(name) : usual),
    set: (word) => keep(name, known.includes(word) ? word : usual),
  };
}

// Something that is on or off.
export function onOrOff(name, usual) {
  const kept = oneOf(name, ['on', 'off'], usual ? 'on' : 'off');
  return { get: () => kept.get() === 'on', set: (on) => kept.set(on ? 'on' : 'off') };
}

// A whole number from `least` to `most`.
export function numberWithin(name, least, most, usual) {
  const within = (number) => Number.isInteger(number) && number >= least && number <= most;
  return {
    get: () => (within(Number(read(name))) ? Number(read(name)) : usual),
    set: (number) => keep(name, String(within(number) ? number : usual)),
  };
}

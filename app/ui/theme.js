// Three themes and "System", which follows the computer's own setting.
// Light until the person picks another; the choice is kept (prefs.js).

import { oneOf } from './prefs.js';

export const THEMES = [['system', 'System'], ['dark', 'Dark'], ['light', 'Light'], ['hc', 'High contrast']];
const SHOWN = ['dark', 'light', 'hc'];

const kept = oneOf('theme', THEMES.map(([name]) => name), 'light');
const dark = window.matchMedia('(prefers-color-scheme: dark)');
const contrast = window.matchMedia('(prefers-contrast: more)');

export const chosen = () => kept.get();

// The theme on screen: the choice, or what the system asks for.
export function shown() {
  if (chosen() !== 'system') return chosen();
  if (contrast.matches) return 'hc';
  return dark.matches ? 'dark' : 'light';
}

function apply() {
  document.body.classList.remove(...SHOWN);
  document.body.classList.add(shown());
}

export function setTheme(name) {
  kept.set(name);
  apply();
}

export function initTheme() {
  dark.addEventListener('change', apply);
  contrast.addEventListener('change', apply);
  apply();
}

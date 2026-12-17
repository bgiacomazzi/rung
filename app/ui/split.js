// The side bar's width: dragged at the bar's edge, or moved with the arrow
// keys when the edge has the focus, and kept for the next time (prefs.js).
// A double-click, or Enter, puts it back.

import { numberWithin } from './prefs.js';

const USUAL = 270;   // as in app.css
const LEAST = 180;
const MOST = 640;
// What is left of the window for the editor at least, with the activity bar.
const KEPT_FOR_THE_REST = 420;
const STEP = 16;

const kept = numberWithin('side', LEAST, MOST, USUAL);

// `handle` is the separator between the side bar and the editor.
export function initSplit(handle) {
  let width = kept.get();
  const most = () => Math.max(LEAST, Math.min(MOST, window.innerWidth - KEPT_FOR_THE_REST));

  function set(wanted) {
    width = Math.round(Math.max(LEAST, Math.min(most(), wanted)));
    document.body.style.setProperty('--side-width', `${width}px`);
    handle.setAttribute('aria-valuemin', LEAST);
    handle.setAttribute('aria-valuemax', most());
    handle.setAttribute('aria-valuenow', width);
  }

  handle.addEventListener('pointerdown', (down) => {
    if (down.button !== 0) return;
    down.preventDefault();
    handle.focus();
    handle.setPointerCapture(down.pointerId);
    document.body.classList.add('resizing');
    const offset = down.clientX - width;
    // The pointer moves more often than the page is drawn: one change a frame.
    let x = down.clientX;
    let frame = 0;
    const move = (event) => {
      x = event.clientX;
      frame = frame || requestAnimationFrame(() => { frame = 0; set(x - offset); });
    };
    const end = () => {
      cancelAnimationFrame(frame);
      set(x - offset);
      kept.set(width);
      document.body.classList.remove('resizing');
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', end);
      handle.removeEventListener('pointercancel', end);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', end);
    handle.addEventListener('pointercancel', end);
  });

  handle.addEventListener('dblclick', () => { set(USUAL); kept.set(width); });

  handle.addEventListener('keydown', (event) => {
    const to = { ArrowLeft: width - STEP, ArrowRight: width + STEP, Home: LEAST, End: most(), Enter: USUAL }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    set(to);
    kept.set(width);
  });

  // A narrower window leaves less room; the width that was kept is not changed by it.
  window.addEventListener('resize', () => set(width));
  set(width);
}

// Runs before the page is first painted, and does one thing: gives the body
// the theme the person chose (theme.js keeps it, under the same key), so
// that the splash is not drawn in one theme and the page in another.
(() => {
  let choice = null;
  try { choice = localStorage.getItem('rung.theme'); } catch { /* light */ }
  if (choice === 'system') {
    choice = matchMedia('(prefers-contrast: more)').matches ? 'hc' : matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }
  document.body.classList.remove('dark', 'light', 'hc');
  document.body.classList.add(['dark', 'light', 'hc'].includes(choice) ? choice : 'light');
})();

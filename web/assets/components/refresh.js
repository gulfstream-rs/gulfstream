/**
 * Runs `callback` periodically while the tab is visible and right after it
 * becomes visible again. A failed run keeps the current content.
 */
export function autoRefresh(callback, seconds) {
  let running = false;
  const run = async () => {
    if (running || document.visibilityState !== 'visible') return;
    running = true;
    try {
      await callback();
    } catch { /* The next run tries again. */ } finally {
      running = false;
    }
  };
  window.setInterval(run, Math.max(1, seconds) * 1000);
  document.addEventListener('visibilitychange', run);
}

// For pictures that are compared: with STILL=1 the clock stands and nothing moves, so the same
// screens give the same files. Import it first.
//   STILL=1 node … before; change; STILL=1 node … after; diff -rq before after
const wanted = !!process.env.STILL;

function stopClock(now) {
  const Real = Date;
  globalThis.Date = class extends Real {
    constructor(...given) {
      super(...(given.length ? given : [now]));
    }
    static now() {
      return now;
    }
  };
}
const NOW = Date.parse('2027-01-05T14:20:00+09:00');
if (wanted) stopClock(NOW);

/** Before the page goes anywhere. */
export async function still(page) {
  if (!wanted) return;
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(stopClock, NOW);
}

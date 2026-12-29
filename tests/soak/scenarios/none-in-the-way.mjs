// Whatever stops the work on one profile, another one can be chosen and collected at once, and the
// first one goes on later where it stopped.
import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'a profile that stopped for any reason stands in the way of no other';

export async function run({ site, app, server, account, other, tell }) {
  /** What stops the work, what the owner is told, and how the cause goes away. */
  const causes = [
    ['the owner', async () => app.ask(['stop']), undefined, async () => undefined],
    ['a pause', async () => app.ask(['pause']), undefined, async () => undefined],
    ['a private profile', async () => site.hidden.set(account, 'private'), 'profile_private', async () => site.hidden.clear()],
    ['a profile that is gone', async () => site.hidden.set(account, 'gone'), 'profile_gone', async () => site.hidden.clear()],
    ['a question of Instagram', async () => { site.asks = 'code'; }, 'check_screen', async () => { site.asks = undefined; }],
    ['pages that changed', async () => { site.redesigned = true; }, 'page_changed', async () => { site.redesigned = false; }],
    ['the end of the app', async () => { await app.kill(); await app.start(); }, undefined, async () => undefined],
  ];
  for (const [what, stops, situation, ends] of causes) {
    tell(`     ${what}`);
    // Enough posts, so that it is still in the middle.
    site.open(account, Array.from({ length: situation ? 14 : 6 }, () => ['person']));
    site.open(other, [['person']]);
    // These are only seen when the work begins: later all goes on in the page that is open.
    const early = situation !== undefined && situation !== 'check_screen';
    if (early) await stops();
    if (early) await app.ask(['collect', account]);
    else await app.collectUntil(account, 1);
    if (!early) await stops();
    if (situation) await app.reached((run) => run.situation === situation, `the word that this is ${situation}`, 600);
    await ends();
    await app.finish('collect', other, '--switch');
    assert.equal((await app.status()).engine.selected, other);
    await app.finish('collect', account, '--switch');
    const { run } = await until(`the end after ${what}`, 30, async () => { const now = await app.status(); return now.run.state === 'done' && now; });
    assert.equal(run.situation, undefined);
  }
  // The place of the photos is away. Another profile can be chosen, and both go on when it is back.
  tell('     the storage');
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  site.open(other, [['person']]);
  await app.collectUntil(account, 1);
  await server.storage.leave();
  try {
    await app.reached(({ state }) => state !== 'working', 'the word of the storage', 300);
    const { code, answers } = await app.run(['stop']);
    tell(`     ${code} ${JSON.stringify(answers.at(-1))}`);
    const chosen = await app.run(['choose', other]);
    tell(`     ${chosen.code} ${JSON.stringify(chosen.answers.at(-1))}`);
  } finally {
    await server.storage.comeBack();
  }
  await app.finish('collect', other, '--switch');
  await app.finish('collect', account, '--switch');
}

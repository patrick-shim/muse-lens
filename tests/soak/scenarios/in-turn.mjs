import assert from 'node:assert/strict';

export const title = 'all profiles while the work on two of them was stopped: these go on first, one of them is private by now';

export async function run({ site, app, accounts }) {
  const [one, two, three] = accounts;
  for (const account of accounts) site.open(account, [['person'], ['person', 'none'], ['person']]);
  for (const account of [one, two]) {
    await app.collectUntil(account, 1);
    await app.ask(['stop']);
    await app.reached((run) => !['working', 'waiting'].includes(run.state), 'the stop');
  }
  site.hidden.set(one, 'private');
  await app.finish('collect', '--all');
  assert.deepEqual((await app.status()).engine.missed, [{ name: one, situation: 'profile_private' }]);
  site.hidden.clear();
  assert.ok(site.asked.some(({ path }) => path.includes(three)), 'the third profile was not looked at');
  // The private one is left as it was, and goes on by itself.
  await app.finish('collect', one);
}

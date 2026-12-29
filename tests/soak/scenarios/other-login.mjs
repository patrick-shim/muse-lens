import assert from 'node:assert/strict';

export const title = 'the owner signs in with another account of Instagram during a collection';

export async function run({ site, app, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person']));
  await app.collectUntil(account, 1);
  const before = site.login;
  site.login = 7654321;
  try {
    // It asks before it opens anything else with the other account.
    await app.told('other_login');
    const seen = site.asked.length;
    assert.equal((await app.status()).run.state, 'needs_you');
    await app.finish('collect', account);
    assert.ok(site.asked.length > seen);
  } finally {
    site.login = before;
  }
  // And back again, which the owner says too.
  await app.ask(['collect', account, '--wait']).catch(() => app.finish('collect', account));
}

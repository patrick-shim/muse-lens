import assert from 'node:assert/strict';

export const title = 'the name of a profile belongs to somebody else, and nothing of theirs is taken until the owner says so';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 4 }, () => ['person']));
  await app.finish('collect', account);
  const before = await server.files();

  site.accounts.set(account, []);
  site.open(account, Array.from({ length: 5 }, () => ['person']));
  const { code } = await app.run(['collect', account, '--wait', '--timeout', '600'], { seconds: 660 });
  assert.notEqual(code, 0);
  await app.told('profile_replaced');
  assert.deepEqual([...(await server.files()).keys()].sort(), [...before.keys()].sort());

  // It was the same person after all, who began anew.
  await app.finish('resume');
  await app.finish('collect', account);
}

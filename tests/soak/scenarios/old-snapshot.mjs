import assert from 'node:assert/strict';

export const title = 'the photo storage goes back to an older state of itself during a collection';

export async function run({ site, app, server, account }) {
  const posts = (count) => Array.from({ length: count }, () => ['person', 'person']);
  site.open(account, posts(3));
  await app.finish('collect', account);
  const then = await server.files();
  site.open(account, posts(4));
  await app.finish('collect', account);
  site.open(account, posts(4));
  await app.collectUntil(account, 2);
  // As a NAS does it: it is away for a moment, and what came since is not there any more.
  await server.storage.leave();
  const since = [...(await server.files()).keys()].filter((path) => !then.has(path) && !path.startsWith('.instagram-'));
  assert.ok(since.length >= 8, `only ${since.length} photos came since`);
  await server.byHand('rm', '-f', ...since);
  await server.storage.comeBack();
  await app.settle(account);
  await app.finish('collect', account);
}

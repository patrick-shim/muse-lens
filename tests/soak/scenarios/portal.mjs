import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the sign-in page of a public wifi answers in place of the server';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  for (const status of [200, 302, 511]) {
    const leave = await server.behindPortal(status);
    try { await sleep(45_000); } finally { await leave(); }
  }
  assert.equal(await app.settle(account), undefined, 'the owner had to go on');
}

import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the database is very slow for minutes, and many screens ask at the same time';

export async function run({ site, app, server, account, tell }) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  await server.database.slow(0.03);
  try {
    await sleep(60_000);
    const began = Date.now();
    const answers = await Promise.allSettled(Array.from({ length: 12 }, () => server.ask('status')));
    tell(`${answers.filter(({ status }) => status === 'fulfilled').length} of 12 screens within ${Math.round((Date.now() - began) / 1000)} s`);
    await sleep(60_000);
  } finally {
    await server.database.slow(0);
  }
  // As after a long absence: whoever waited comes at once.
  await server.stop();
  await server.start();
  const answers = await Promise.all(Array.from({ length: 12 }, () => server.ask('status')));
  assert.equal(answers.length, 12);
  const why = await app.settle(account);
  assert.equal(why, undefined, `the owner had to go on: ${JSON.stringify(why)}`);
  assert.deepEqual(await server.givenUp(), []);
}

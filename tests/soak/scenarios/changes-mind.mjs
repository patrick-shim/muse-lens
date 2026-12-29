import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the owner wants another profile during a rest, pauses, and goes on with both later';

export async function run({ site, app, server, accounts, account }) {
  const other = accounts.find((name) => name !== account);
  site.open(account, Array.from({ length: 4 }, () => ['person', 'person']));
  site.open(other, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  site.tooMany = true;
  await app.reached((run) => run.state === 'waiting', 'the rest');
  const { until } = (await app.status()).run;
  site.tooMany = false;

  // The other one is taken at once, and rests as long: the limit is the account's.
  const asked = site.asked.length;
  await app.ask(['collect', other, '--switch']);
  await app.reached((run) => run.state === 'waiting' && run.profile === other, 'the same rest for the other profile');
  assert.ok(Math.abs((await app.status()).run.until - until) < 60_000, 'the rest has another end');
  await sleep(20_000);
  assert.deepEqual(site.asked.slice(asked), []);

  // A pause does not end the rest, and says so.
  await app.ask(['pause']);
  assert.ok(Math.abs((await app.status()).run.restsUntil - until) < 60_000, 'the pause does not tell of the rest');
  await server.restedFor(25, true);
  await app.finish('collect', other);
  // The work that was put aside goes on, and nothing of it is missing.
  await app.finish('collect', account);
}

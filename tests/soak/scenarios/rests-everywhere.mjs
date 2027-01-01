import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'Instagram asks one computer to slow down: another one with another login rests as long, and goes on alone afterwards';

const HOUR = 3_600_000;

export async function run({ site, app, another, server, account, other }) {
  // The rest of eight hours has to end by day. At night each computer would wait for a morning of its own.
  await server.noon(13);
  // They are signed in with two accounts of the owner.
  site.stay.add(site.login);
  site.login = 7654321;
  const second = await another();
  site.open(other, [['person']]);
  await second.finish('collect', other);
  site.open(account, [['person'], ['person', 'person'], ['person'], ['person'], ['person', 'none']]);
  await app.collectUntil(account, 1);
  site.tooMany = true;
  await app.told('too_many_requests', 300);
  const { until } = (await app.status()).run;
  site.tooMany = false;

  // The owner tries to go on with the other computer instead.
  const asked = site.asked.length;
  await second.ask(['collect', account]);
  await second.told('too_many_requests', 200);
  const rest = (await second.status()).run;
  assert.ok(rest.state === 'waiting' && Math.abs(rest.until - until) < 60_000, `the other computer rests until ${rest.until} instead of ${until}`);
  await sleep(60_000);
  // The first one does not wait any more for work that it does not have, and says why.
  assert.notEqual((await app.status()).run.state, 'waiting');
  assert.ok(JSON.stringify(await app.logs(200)).includes('another computer may have it'), 'nobody was told where the work went');
  const seen = site.asked.slice(asked).filter(({ path }) => path !== '/');
  assert.deepEqual(seen, [], 'the other computer asked Instagram during the rest');

  // Nine hours later it goes on, and the first one is asked to do the same.
  await server.restedFor(9);
  await second.ask(['cancel-wait']);
  await second.collectUntil(account, 1);
  await app.ask(['collect', account]);
  await app.told('other_computer', 600);
  await app.ask(['stop']);
  await second.settle(account);
  await app.settle(account);
}

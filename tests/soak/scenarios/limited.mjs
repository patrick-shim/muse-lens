import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'Instagram asks to slow down in the middle of a list: the app rests for hours, whatever happens to it';

const HOUR = 3_600_000;

export async function run({ site, app, server, account }) {
  // The refusal comes for more of the list, while the page itself stays as it was.
  // Few posts, for afterwards the app takes more than a minute for each.
  site.shows = 6;
  site.open(account, Array.from({ length: 8 }, () => ['person']));
  site.tooMany = 'lists';
  await app.ask(['collect', account]);
  await app.reached((run) => run.state === 'waiting', 'the rest');
  const { situation, until } = (await app.status()).run;
  assert.equal(situation, 'too_many_requests');
  assert.ok(until > Date.now() + 7.9 * HOUR, 'the rest is too short');

  // Neither the owner nor a restart cuts it short, and nothing is asked meanwhile.
  site.tooMany = false;
  const asked = site.asked.length;
  assert.equal((await app.run(['resume'])).code, 1);
  await app.kill();
  await app.start();
  await app.reached((run) => run.state === 'waiting', 'the rest after a restart');
  assert.ok(Math.abs((await app.status()).run.until - until) < 60_000, 'the rest has another end');
  // Longer than an engine may say nothing.
  await sleep(200_000);
  assert.deepEqual(site.asked.slice(asked), []);

  // Nine hours later the owner goes on by hand.
  await app.ask(['cancel-wait']);
  await server.restedFor(9);
  await app.finish('collect', account);
  site.shows = 12;
}

// After fifty posts a computer rests for one to two hours, and nothing that happens meanwhile changes
// that: a new start of the app or of the server, another profile, a pause of its owner.
import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the fiftieth post begins a long rest, in which nothing is asked whatever is started anew, and then the profile goes on where it was';

const MINUTE = 60_000;

export async function run({ site, app, server, account, other, tell }) {
  // The server knows the computer only once that asked something.
  site.open(other, [['person']]);
  await app.finish('collect', other);
  const posts = 5;
  site.open(account, Array.from({ length: posts }, () => ['person']));
  await server.sinceTheRest(48);
  await app.ask(['collect', account]);
  const rests = async (what) => {
    await app.reached((run) => run.state === 'waiting' && run.situation === 'rest', what, 300);
    return (await app.status()).run;
  };
  const begun = await rests('the long rest');
  const left = (begun.until - Date.now()) / MINUTE;
  assert.ok(left > 58 && left <= 120, `it rests for ${left} minutes`);
  // What was collected of the profile before counts as done, too.
  assert.equal(begun.postsTotal - begun.postsDone, posts - 2, 'the last post was not finished, or one more was opened');
  tell(`   ${Math.round(left)} minutes`);

  await sleep(5_000);
  const asked = site.asked.length;
  const still = async (what) => {
    const { until } = await rests(what);
    assert.ok(Math.abs(until - begun.until) < MINUTE, `${what}: the rest has another end`);
    await sleep(15_000);
    assert.equal(site.asked.length, asked, `${what}: something was asked in the rest`);
    tell(`   ${what}: it rests on`);
  };
  await app.quit();
  await app.start();
  await still('a new start of the app');
  await app.kill();
  await app.start();
  await still('the app was killed');
  await server.stop();
  await server.start();
  await still('a new start of the server');
  // It is added up over the profiles, so another one has to wait, too.
  site.open(other, [['person'], ['person']]);
  await app.ask(['cancel-wait']);
  await app.ask(['collect', other]);
  await still('another profile');
  await app.ask(['cancel-wait']);
  await app.ask(['collect', account]);
  await still('the first profile again');
  await app.ask(['pause']);
  await app.quit();
  await app.start();
  await sleep(15_000);
  assert.equal((await app.status()).run.state, 'paused');
  assert.equal(site.asked.length, asked, 'something was asked while it was paused');
  await app.ask(['resume']);
  await still('a pause of its owner');

  await server.restedFor(3);
  await app.run(['cancel-wait']);
  await app.finish('collect', account);
  await app.finish('collect', other);
  await app.settle(account);
}

import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'two profiles with many posts have their turns of fifty, while the app and the server are killed in the middle';
/** It needs profiles without posts. */
export const fresh = true;

const SHARE = 50;

/** What each job of a profile did, the first one first: so many posts it took, and so many it left to the next. */
const jobs = (server, account) =>
  server.rows(`SELECT j.id, j.state,
      (SELECT count(*)::int FROM job_posts t WHERE t.job_id=j.id AND t.job_state='accepted') AS took,
      (SELECT count(*)::int FROM job_posts t WHERE t.job_id=j.id AND t.job_state='deferred_limit') AS left
    FROM jobs j JOIN profiles r ON r.id=j.profile_id WHERE r.username='${account}' ORDER BY j.created_at`);
/** The posts that were opened since, in this order. */
const opened = (site, since) => site.asked.slice(since).flatMap(({ path }) => path.match(/\/p\/([^/?]+)/)?.[1] ?? []).filter((code, at, all) => all[at - 1] !== code);

export async function run({ site, app, server, accounts, tell }) {
  // Fresh ones, of which no other scenario has posts.
  const [one, two] = accounts;
  const known = Object.fromEntries([one, two].map((name) => [name, site.accounts.get(name)?.length ?? 0]));
  assert.deepEqual(known, { [one]: 0, [two]: 0 }, 'this scenario begins with new profiles, so it comes first');
  site.datedCodes = true;
  site.open(one, Array.from({ length: 2 * SHARE + 8 }, () => ['person']));
  site.open(two, Array.from({ length: SHARE + 7 }, () => ['person']));
  const began = site.asked.length;
  /** Until the profile has its turn and so many posts of this visit are done. */
  const turn = (name, posts, what) =>
    until(what, 3_600, async () => {
      const { run, engine } = await app.status();
      return run.state === 'working' && engine.chosen?.left[0] === name && run.postsDone >= posts;
    }, 1_000);

  /** Without the rests that spread the work over a day. What is counted here stays the same. */
  const hurried = () => server.ask('dev-mode', 'on', '--yes');
  /** Hours pass, which also end the developer mode. */
  const later = async () => {
    await server.restedFor(5);
    await hurried();
  };
  await hurried();

  // The first visit: the app is killed, and then the server.
  await app.ask(['collect', one, two]);
  await app.reached((run) => run.postsDone >= 15, 'fifteen posts of the first visit', 600);
  await app.kill();
  await app.start();
  await app.reached((run) => run.state === 'working' && run.postsDone >= 30, 'the first visit after the app was killed', 600);
  await server.kill();
  await sleep(8_000);
  await server.start();
  const firstLeft = async () => (await jobs(server, one)).filter(({ state }) => state === 'succeeded');
  for (let waited = 0; !(await firstLeft()).length; waited += 3) {
    assert.ok(waited < 3_600, `the first visit does not end: ${JSON.stringify(await app.status())}`);
    await sleep(3_000);
  }
  const first = await jobs(server, one);
  tell(`   the first visit: ${JSON.stringify(first)}`);
  assert.deepEqual(first.map(({ took, left }) => [took, left]), [[SHARE, SHARE + 8]]);
  assert.equal(new Set(opened(site, began)).size, SHARE);

  await later();
  // The other profile has its turn. Meanwhile the first one publishes, and the app is closed and opened.
  await turn(two, 1, 'the turn of the second profile');
  const added = [3, 2, 1].map((seconds) => site.publish(one, ['person'], Date.now() - seconds * 1_000).code);
  await app.quit();
  await sleep(2_000);
  await app.start();
  await turn(two, 1, 'the turn of the second profile after a restart');
  const before = site.asked.length;
  await later();
  const its = new Set(site.accounts.get(one).map(({ code }) => code));
  const since = () => opened(site, before).filter((code) => its.has(code));
  await until('the second visit to the first profile', 3_600, () => since().length >= 1, 1_000);
  tell(`   new: ${added}, opened first: ${since()[0]}`);
  assert.ok(added.includes(since()[0]), 'the second visit did not begin with a new post');
  await until('the middle of the second visit', 1_200, () => since().length >= 12, 1_000);
  assert.deepEqual(since().slice(0, 3).toSorted(), added.toSorted());
  await app.kill();
  await app.start();
  await later();
  await app.reached((run) => run.state === 'done', 'the end of both profiles', 1_800);

  const all = {};
  for (const name of [one, two]) all[name] = (await jobs(server, name)).map(({ state, took, left }) => [state, took, left]);
  tell(`   ${JSON.stringify(all)}`);
  assert.deepEqual(all[one], [['succeeded', SHARE, SHARE + 8], ['succeeded', SHARE, 11], ['succeeded', 11, 0]]);
  assert.deepEqual(all[two], [['succeeded', SHARE, 7], ['succeeded', 7, 0]]);
  // Each page once. Only those that were open when something was killed or closed may come twice.
  const times = Map.groupBy(opened(site, began), (code) => code);
  const twice = [...times].filter(([, pages]) => pages.length > 1).map(([code]) => code);
  tell(`   ${times.size} posts were opened, ${twice.length} of them more than once`);
  assert.equal(times.size, 2 * SHARE + 8 + 3 + SHARE + 7);
  assert.ok(twice.length <= 4, `opened again: ${twice}`);
  const { chosen } = (await app.status()).engine;
  assert.ok(chosen.over && chosen.missed.length === 0, JSON.stringify(chosen));
  site.datedCodes = false;
}

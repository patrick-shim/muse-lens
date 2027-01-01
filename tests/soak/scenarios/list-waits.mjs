// As in an evening in which a visit had opened its fifty posts, and only part of a long list could
// still be read before the night: it waited until the next morning, with nothing else to do.
import assert from 'node:assert/strict';
import { openings, visits } from '../world/turns.mjs';
import { until } from '../world/waiting.mjs';

export const title = 'hardly any list may be read: visits to a long profile open what is known and end, and a later one reads the list to its end';

const SHARE = 50;
const POSTS = 3 * SHARE;
/** The page shows twelve posts and loads six more with each scroll to its end. */
const loadsFor = (posts) => (posts - 12) / 6 + 1;

export async function run({ site, app, server, random, tell }) {
  const number = Math.floor(random() * 1e9);
  const [account, other] = ['long', 'short'].map((name) => `soak_${name}${number}`);
  for (const name of [account, other]) await app.ask(['profiles', 'add', name, '--folder', name]);
  site.datedCodes = true;
  // The last profile of a turn is collected to its end and waits for its list, as nobody comes after it. So this
  // one still has posts left when the long one is visited for the second time.
  site.open(other, Array.from({ length: SHARE + 6 }, () => ['person']));
  site.open(account, Array.from({ length: POSTS }, () => ['person']));
  const began = site.asked.length;
  /** The long rest after fifty posts is over, and for two hours nothing but the page itself holds the work up. */
  const later = async () => {
    await server.restedFor(5);
    await server.ask('dev-mode', 'on', '--yes');
  };
  /** Once visit `count` took so many posts, the day has only so many lists left. The next ones are free in two hours. */
  const scarce = async (count, posts, lists) => {
    await until(`${posts} posts of visit ${count}`, 1_800, async () => (await visits(server, account))[count - 1]?.took >= posts, 100);
    // What the other profile took does not count against the limits of an hour.
    if (count > 1) await server.restedFor(5);
    await server.listsRead(500 - lists, 22);
    // Its posts count towards the long rest as well, which would begin before the end of this visit.
    if (count > 1) await server.sinceTheRest(0);
    await server.ask('dev-mode', 'off');
  };
  const listed = async () => (await server.rows(`SELECT count(*)::int AS posts FROM posts p JOIN profiles r ON r.id=p.profile_id WHERE r.username='${account}' AND EXISTS (SELECT FROM job_posts t WHERE t.post_id=p.id)`))[0].posts;
  const left = async () => (await server.rows(`SELECT count(*)::int AS times FROM events e JOIN jobs j ON j.id::text=e.detail->>'target_id' JOIN profiles r ON r.id=j.profile_id WHERE r.username='${account}' AND e.event_type='audit' AND e.detail->>'action'='job.complete' AND e.detail->'detail'->>'list_left'='true'`))[0].times;
  const ended = async (count, seconds = 1_500) => {
    const all = await until(`the end of visit ${count}`, seconds, async () => {
      const { run } = await app.status();
      const now = await visits(server, account);
      // It may rest after fifty posts, which is no wait for a list.
      assert.ok(!(run.state === 'waiting' && run.profile === account && run.lists), `visit ${count} waits for its list: ${JSON.stringify(run)}`);
      return now.length >= count && now.slice(0, count).every(({ state }) => state === 'succeeded') && now.slice(0, count);
    }, 1_000).catch(async (error) => { throw new Error(`${error.message}: ${JSON.stringify([(await app.status()).run, await visits(server, account)])}`); });
    tell(`   visit ${count}: ${JSON.stringify(all.at(-1))}, the lists showed ${await listed()} of ${POSTS} posts, left open ${await left()} times`);
    return all;
  };

  await later();
  await app.ask(['collect', account, other]);
  await scarce(1, 44, loadsFor(102));
  const first = await ended(1);
  const seen = await listed();
  assert.equal(first[0].took, SHARE);
  assert.ok(seen > SHARE && seen < POSTS, `the lists showed ${seen} posts`);
  assert.equal(await left(), 1);

  // The next one knows after the top that more would show it nothing new.
  await later();
  await scarce(2, 42, 4);
  const second = await ended(2);
  assert.equal(second[1].took, Math.min(SHARE, seen - SHARE), JSON.stringify(second));
  assert.equal(await listed(), seen, 'the known part of the list was read for nothing');
  assert.equal(await left(), 2);

  for (let visit = 3; (await listed()) < POSTS || (await visits(server, account)).some(({ left, state }, at, all) => at === all.length - 1 && (left || state !== 'succeeded')); visit++) {
    assert.ok(visit < 6, 'the list is never read to its end');
    await later();
    await ended(visit);
  }
  assert.equal(await left(), 2);
  await later();
  await app.reached((run) => run.state === 'done', 'the end of both', 900);
  const codes = site.accounts.get(account).map(({ code }) => code);
  const times = new Map([...openings(site, began)].filter(([code]) => codes.includes(code)));
  assert.deepEqual([...times.keys()].toSorted(), codes.toSorted(), 'a post was lost');
  assert.deepEqual([...times].filter(([, each]) => each > 1), [], 'a post was opened again');
  site.datedCodes = false;
  for (const name of [account, other]) await app.ask(['profiles', 'archive', name]);
}

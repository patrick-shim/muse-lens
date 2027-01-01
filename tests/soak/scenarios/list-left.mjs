// As with a long profile that was begun long ago: the run was cut in the middle of the list, and the
// posts that it showed until then are more than a visit takes.
import assert from 'node:assert/strict';
import { openings, visits } from '../world/turns.mjs';
import { until } from '../world/waiting.mjs';

export const title = 'a visit is full while much of the list was never read, and no post is lost for the next one';

const SHARE = 50;
const POSTS = 2 * SHARE + 20;

export async function run({ site, app, server, random, tell }) {
  // Only with another one that has its turn, too, does a visit end after fifty posts.
  const number = Math.floor(random() * 1e9);
  const [account, other] = ['long', 'short'].map((name) => `soak_${name}${number}`);
  for (const name of [account, other]) await app.ask(['profiles', 'add', name, '--folder', name]);
  site.open(other, [['person']]);
  site.datedCodes = true;
  site.open(account, Array.from({ length: POSTS }, () => ['person']));
  const began = site.asked.length;
  const later = async () => {
    await server.restedFor(5);
    await server.ask('dev-mode', 'on', '--yes');
  };
  const listed = async () => (await server.rows(`SELECT count(*)::int AS posts FROM job_posts t JOIN jobs j ON j.id=t.job_id JOIN profiles r ON r.id=j.profile_id WHERE r.username='${account}' AND j.id=(SELECT id FROM jobs WHERE profile_id=r.id ORDER BY created_at DESC LIMIT 1)`))[0]?.posts ?? 0;

  // The app is killed in the middle of the list, before any post is opened.
  await later();
  await app.ask(['collect', account, other]);
  const seen = await until('the middle of the list', 600, async () => {
    const posts = await listed();
    return posts > SHARE + 5 && posts;
  }, 100);
  await app.kill();
  assert.ok(seen < POSTS, 'the list was read to its end before the app was killed');
  tell(`   killed with ${seen} of ${POSTS} posts of the list`);

  // It goes on with what it knows, and is full before it reads on.
  await app.start();
  const full = await until('fifty posts', 900, async () => {
    const [visit] = await visits(server, account);
    return visit.took >= SHARE && { ...visit, seen: await listed() };
  }, 200);
  tell(`   full with ${full.seen} of ${POSTS} posts of the list`);
  assert.ok(full.seen < POSTS, 'the list was read before the visit was full');
  const ended = async (count) => {
    const all = await visits(server, account);
    return all.length >= count && all.slice(0, count).every(({ state }) => state === 'succeeded') && all.slice(0, count);
  };
  // The other one is done by then, and the last that is to come is collected whole.
  const expected = [[SHARE, POSTS - SHARE], [POSTS - SHARE, 0]];
  for (const visit of [1, 2]) {
    const all = await until(`the end of visit ${visit}`, 1_800, () => ended(visit), 1_000);
    tell(`   visit ${visit}: ${JSON.stringify(all.at(-1))}`);
    assert.deepEqual(all.map(({ took, left }) => [took, left]), expected.slice(0, visit));
    await later();
  }
  await app.reached((run) => run.state === 'done', 'the end of both', 900);
  const codes = site.accounts.get(account).map(({ code }) => code);
  const times = new Map([...openings(site, began)].filter(([code]) => codes.includes(code)));
  const again = [...times].filter(([, each]) => each > 1);
  assert.deepEqual([...times.keys()].toSorted(), codes.toSorted(), 'a post was lost');
  assert.ok(again.length <= 1, `opened again: ${JSON.stringify(again)}`);
  site.datedCodes = false;
  for (const name of [account, other]) await app.ask(['profiles', 'archive', name]);
}

import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

// First by its name, because only a profile without any posts is a new one.
export const title = 'a new profile with a long list: its newest posts come first, the app is killed while it reads the rest, and later the list goes on when no more posts may be opened that day';

const POSTS = 150;

export async function run({ site, app, server, account }) {
  const fresh = !site.accounts.has(account);
  site.open(account, Array.from({ length: POSTS }, () => ['person']));
  const look = async () => (await server.rows(`SELECT j.reached_end OR j.discovery_closed AS whole,
      (SELECT count(*) FROM job_posts s WHERE s.job_id=j.id) AS found,
      (SELECT count(*) FROM job_posts s WHERE s.job_id=j.id AND s.carousel_complete) AS saved
    FROM jobs j JOIN profiles p ON p.id=j.profile_id WHERE p.username='${account}' ORDER BY j.created_at DESC, j.id LIMIT 1`))[0] ?? { found: 0 };
  // Elsewhere the hours between so many posts pass at once.
  let hurried = true;
  let over = false;
  let passing = Promise.resolve();
  const hours = (async () => { while (!over) { if (hurried) await (passing = server.restedFor(25)); await sleep(15_000); } })();
  try {
    if (fresh) {
      await app.ask(['collect', account]);
      await until('the first photos', 300, async () => (await look()).saved >= 3);
      const first = await look();
      assert.ok(first.whole === false && first.found >= 36 && first.found < 60, `not the first posts: ${JSON.stringify(first)}`);
      await until('the rest of the list', 900, async () => (await look()).found >= 80);
      const later = await look();
      assert.ok(later.whole === false && later.saved >= 36 && later.saved < 40, `the list did not follow the first posts: ${JSON.stringify(later)}`);
      await app.kill();
      hurried = false;
      // On a busy computer it would write over the posts that are opened below.
      await passing;
      await sleep(5_000);
      await server.opened(await server.aDay());
      await app.start();
      await app.run(['collect', account]);
      await until('the whole list', 600, async () => (await look()).whole);
      const full = await look();
      assert.ok(full.found === POSTS && full.saved === later.saved, `posts were opened above the limit: ${JSON.stringify(full)}`);
      // Also after the end of the app without a goodbye it goes on by itself, and calls nobody.
      await app.told('pace_day');
      await sleep(20_000);
      assert.equal((await app.status()).run.state, 'waiting');
      hurried = true;
      await server.restedFor(25);
      await app.ask(['cancel-wait']);
    }
    await app.finish('collect', account);
    assert.ok((await look()).whole);
  } finally {
    over = true;
    await hours;
  }
}

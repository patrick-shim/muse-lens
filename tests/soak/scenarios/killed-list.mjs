import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'the app is killed three times before it knows the whole list, and goes on with the posts it found';

export async function run({ site, app, server, account }) {
  // The page shows twelve posts and loads six more for every scroll to its end.
  site.open(account, Array.from({ length: 30 }, (_, i) => [i % 7 ? 'person' : 'none']));
  const shown = new Set(site.accounts.get(account).slice(0, 30).map(({ code }) => code));
  const list = async () => {
    const [row] = await server.rows(`SELECT j.reached_end OR j.discovery_closed AS whole,
        (SELECT count(*) FROM job_posts s WHERE s.job_id=j.id) AS found
      FROM jobs j JOIN profiles p ON p.id=j.profile_id WHERE p.username='${account}' ORDER BY j.created_at DESC, j.id LIMIT 1`);
    return row ?? { found: 0 };
  };
  const kept = async () => (await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s
      JOIN posts o ON o.id=s.post_id JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`))
    .filter(({ code }) => shown.has(code)).length;
  const isOpen = async () => assert.equal((await list()).whole, false, 'a list that was cut off counts as whole');

  // Chromium writes a sign-in of the last seconds only now. This is about the list.
  await app.quit();
  await app.start();
  const before = (await list()).found;
  await app.ask(['collect', account]);
  await until('the first posts of the list', 120, async () => { const { found, whole } = await list(); return whole === false && found > 0 && found !== before; }, 200);
  await app.kill();
  await isOpen();
  assert.equal(await kept(), 0);

  // The photos of the posts it found come first. The list is not opened before.
  const asked = site.asked.length;
  await app.start();
  await app.ask(['collect', account]);
  await until('photos of posts from the list that was cut off', 300, async () => (await kept()) >= 2, 200);
  await isOpen();
  await app.kill();
  const first = site.asked.slice(asked).map(({ path }) => path).find((path) => path === `/${account}/` || path.includes('/p/'));
  assert.ok(first?.includes('/p/'), `the app opened ${first} first`);

  // Once more, a little further on.
  const reached = await kept();
  await app.start();
  await app.ask(['collect', account]);
  await until('more photos', 300, async () => (await kept()) > reached, 200);
  await app.kill();
  await app.start();
  await app.finish('collect', account);
  assert.equal((await list()).whole, true);
}

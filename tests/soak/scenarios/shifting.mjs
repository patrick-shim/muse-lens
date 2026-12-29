import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'posts are published and deleted while the app reads the list';

export async function run({ site, app, server, account }) {
  // The page shows twelve posts and loads six more for every scroll to its end.
  site.open(account, Array.from({ length: 30 }, () => ['person']));
  const codes = site.accounts.get(account).map(({ code }) => code);
  const found = async () => (await server.rows(`SELECT o.shortcode AS code FROM job_posts s JOIN jobs j ON j.id=s.job_id
      JOIN profiles p ON p.id=j.profile_id JOIN posts o ON o.id=s.post_id WHERE p.username='${account}'`)).map(({ code }) => code);

  await app.ask(['collect', account]);
  await until('the first posts of the list', 120, async () => (await found()).includes(codes[0]), 200);
  // One that the app knows and will open, and one further down that it has not seen yet.
  const reached = new Set(await found());
  const seen = codes.findLast((code) => reached.has(code));
  const unseen = codes.find((code) => !reached.has(code));
  site.remove(account, seen);
  if (unseen) site.remove(account, unseen);
  site.open(account, [['person'], ['person', 'none']]);
  await app.settle(account);
  // What was published above the place that the app had reached comes with the next collection.
  await app.finish('collect', account);

  const kept = new Set((await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s JOIN posts o ON o.id=s.post_id
      JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`)).map(({ code }) => code));
  assert.ok(unseen, 'the whole list was read at once, so nothing moved');
  assert.ok(!kept.has(unseen));
}

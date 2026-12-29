import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'one post is only found through the list, of which no more may be read today: the others are saved meanwhile';

export async function run({ site, app, server, account, other }) {
  // The server counts for this login from its first collection on.
  site.open(other, [['person']]);
  await app.finish('collect', other);
  site.open(account, Array.from({ length: 24 }, () => ['person']));
  const shown = site.accounts.get(account).slice(0, 24).map(({ code }) => code);
  // The oldest posts are opened first.
  const linked = shown.at(-2);
  site.elsewhere.add(linked);
  const kept = async () => (await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s
      JOIN posts o ON o.id=s.post_id JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`))
    .map(({ code }) => code).filter((code) => shown.includes(code));

  // An earlier scenario may have read the list of the same profile.
  const read = async () => (await server.rows(`SELECT j.id FROM jobs j JOIN profiles p ON p.id=j.profile_id
      WHERE p.username='${account}' AND j.reached_end`)).length;
  const before = await read();
  const asked = site.asked.length;
  await app.ask(['collect', account]);
  await until('the whole list', 300, async () => (await read()) > before, 100);
  await server.listsRead(500, 22);
  await app.reached((run) => run.state === 'waiting', 'the rest', 900);
  await until('the other posts', 60, async () => (await kept()).length === shown.length - 1);
  assert.ok(!(await kept()).includes(linked), 'the post was found without the list');

  // The next day its address is right again.
  site.elsewhere.delete(linked);
  await app.ask(['cancel-wait']);
  await server.listsRead(0, 22);
  await app.finish('collect', account);
  await until('all posts', 60, async () => (await kept()).length === shown.length);
  const opened = site.asked.slice(asked).filter(({ byPage }) => byPage).map(({ path }) => /\/p\/(\w+)/.exec(path)?.[1])
    .filter((code) => shown.includes(code) && code !== linked);
  assert.equal(opened.length, new Set(opened).size, 'a post was opened twice');
}

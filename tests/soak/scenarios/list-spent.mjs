import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'no more of a list may be read today: the posts that it showed are saved, and the rest follows later';

const HOUR = 3_600_000;

export async function run({ site, app, server, account, other }) {
  // The server counts for this login from its first collection on.
  site.open(other, [['person']]);
  await app.finish('collect', other);
  // The page shows twelve posts and loads six more for every scroll to its end. Of so many it
  // does not hold all at once.
  site.open(account, Array.from({ length: 54 }, () => ['person']));
  const shown = site.accounts.get(account).slice(0, 54).map(({ code }) => code);
  const kept = async () => (await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s
      JOIN posts o ON o.id=s.post_id JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`))
    .map(({ code }) => code).filter((code) => shown.includes(code));

  // The day has two loads left, and the next one is free in two hours.
  await server.listsRead(498, 22);
  const asked = site.asked.length;
  const began = Date.now();
  await app.ask(['collect', account]);
  await app.reached((run) => run.state === 'waiting', 'the rest', 600);
  const { run } = await app.status();
  assert.ok(run.until > began + 1.8 * HOUR && run.until < Date.now() + 2.2 * HOUR, `it rests until ${new Date(run.until).toISOString()}`);
  const first = await kept();
  assert.ok(first.length >= 12 && first.length < 54, `${first.length} posts were saved before the rest`);
  assert.deepEqual(first.filter((code) => !shown.slice(0, first.length).includes(code)), [], 'older posts came before newer ones');

  await app.ask(['cancel-wait']);
  await server.listsRead(0, 22);
  // These are more than fifty posts, and only the lists are looked at here: no long rest.
  await server.ask('dev-mode', 'on', '--yes');
  await app.finish('collect', account);
  await server.ask('dev-mode', 'off');
  await until('all posts', 60, async () => (await kept()).length === 54);
  const opened = site.asked.slice(asked).filter(({ byPage }) => byPage).map(({ path }) => /\/p\/(\w+)/.exec(path)?.[1]).filter((code) => shown.includes(code));
  assert.equal(opened.length, new Set(opened).size, 'a post was opened twice');
}

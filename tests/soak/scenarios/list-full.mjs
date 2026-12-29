import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'no list may be read today at all when the collection begins: it waits for the day, and then saves everything';

const HOUR = 3_600_000;

export async function run({ site, app, server, account, other }) {
  // The server counts for this login from its first collection on.
  site.open(other, [['person']]);
  await app.finish('collect', other);
  const codes = site.open(account, Array.from({ length: 3 }, () => ['person'])) ?? site.accounts.get(account).slice(0, 3).map(({ code }) => code);

  await server.listsRead(500, 22);
  const pages = () => site.asked.filter(({ byPage }) => byPage).length;
  const before = pages();
  const began = Date.now();
  await app.ask(['collect', account]);
  await app.reached((run) => run.state === 'waiting', 'the wait for the day', 120);
  const { run } = await app.status();
  assert.ok(run.until > began + 1.8 * HOUR && run.until < Date.now() + 2.2 * HOUR, `it rests until ${new Date(run.until).toISOString()}`);
  assert.equal(pages(), before, 'a page was opened');

  await app.ask(['cancel-wait']);
  await server.listsRead(0, 22);
  await app.finish('collect', account);
  const kept = async () => (await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s
      JOIN posts o ON o.id=s.post_id JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`)).map(({ code }) => code);
  await until('all posts', 60, async () => codes.every(Boolean) && (await kept()).filter((code) => codes.includes(code)).length === 3);
}

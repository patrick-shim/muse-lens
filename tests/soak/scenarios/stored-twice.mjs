import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'a photo that an older app stored twice in its post goes to the trash, and stays there';

export async function run({ site, server, app, account }) {
  site.open(account, [['person', 'person', 'person', 'person'], ['person']]);
  const post = site.accounts.get(account).find(({ photos }) => photos.length === 4);
  await app.finish('collect', account);
  const records = () => server.rows(`SELECT s.id, s.slide_index AS slide, s.file_id AS photo, s.source_path AS path, l.state FROM post_photos s
    JOIN posts o ON o.id=s.post_id LEFT JOIN photo_locations l ON l.id=s.location_id WHERE o.shortcode='${post.code}' ORDER BY 2`);
  // Its owner took out the second photo. The older app went by the numbers: it stored the third
  // one once more, smaller, and wrote its name over that of the second one.
  site.takeOut(post, 1);
  await server.renamed(post.code, 2, 3);
  const [, twice, stays] = await records();
  assert.equal(twice.path, stays.path);
  await server.answers('trash', 'put', String(twice.photo), '--last', '--yes');
  await until('the photo in the trash', 180, async () => (await records())[1].state === 'trashed');

  const pages = () => site.asked.filter(({ path, byPage }) => byPage && path.includes(`/p/${post.code}`)).length;
  const before = pages();
  await app.finish('collect', account);
  const opened = pages();
  assert.ok(opened > before, 'a photo that is not in the archive is looked for once');
  assert.deepEqual((await records()).map(({ state }) => state), ['retained', 'trashed', 'retained', 'retained']);
  // Instagram does not have it any more, so the post is left alone from now on.
  for (let i = 0; i < 2; i++) await app.finish('collect', account);
  assert.equal(pages(), opened, 'the post was opened again');
  assert.equal((await records()).length, 4);
}

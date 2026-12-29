import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the owner deletes, moves, renames and damages photos in the archive during a collection';

// The server leaves a file alone that was changed a moment ago.
const SETTLED = 65_000;

export async function run({ site, app, server, account }) {
  const ours = async () => (await server.rows(`SELECT l.relative_path AS path, o.shortcode AS code, s.slide_index AS slide
    FROM post_photos s JOIN posts o ON o.id=s.post_id JOIN profiles r ON r.id=o.profile_id JOIN photo_locations l ON l.id=s.location_id
    WHERE r.username='${account}' AND l.state='retained' ORDER BY 2, 3`)).map(({ path }) => path);
  site.open(account, [['person', 'person'], ['person', 'person'], ['person', 'person']]);
  await app.finish('collect', account);
  const [deleted, moved, renamed, cut, broken] = await ours();
  assert.ok(broken, 'there are not enough photos to change');

  site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  await server.byHand('mkdir', '-p', '모은 사진/여름 휴가');
  await server.byHand('rm', deleted);
  await server.byHand('mv', moved, '모은 사진/여름 휴가/바다 📷.png');
  await server.byHand('mv', renamed, `${renamed.slice(0, renamed.lastIndexOf('/'))}/내가 고른 사진.png`);
  // A copy that was cut off, and one whose disk went bad.
  await server.byHand('truncate', '--size', '2000', cut);
  await server.byHand('cp', '/etc/passwd', broken);
  // And one of the photos that this collection has saved just now.
  const fresh = (await ours()).find((path) => ![deleted, moved, renamed, cut, broken].includes(path));
  await server.byHand('rm', '-f', fresh);
  await app.settle(account);

  // What is gone comes back with the next collections, and what only moved is not taken twice.
  await sleep(SETTLED);
  await app.finish('collect', account);
  // Of the damaged ones the owner is told. Nobody else deletes them.
  const [{ damaged }] = await server.rows(`SELECT result->'damaged' AS damaged FROM processing_tasks t JOIN profiles r ON r.id=t.profile_id
    WHERE t.kind='archive_scan' AND t.state='done' AND r.username='${account}' ORDER BY t.finished_at DESC LIMIT 1`);
  assert.deepEqual(damaged.toSorted(), [cut, broken].toSorted());
  await server.byHand('rm', cut, broken);
  await sleep(SETTLED);
  await app.finish('collect', account);
  const files = await server.files();
  for (const path of ['모은 사진/여름 휴가/바다 📷.png']) assert.ok(files.has(path), `${path} stayed where the owner put it`);
}

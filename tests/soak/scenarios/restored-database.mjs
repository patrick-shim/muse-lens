import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the database goes back to an older backup in the middle of a collection';

// The server leaves a file alone that was changed a moment ago.
const SETTLED = 65_000;

export async function run({ site, app, server, account }) {
  const known = async () => (await server.rows(`SELECT 1 FROM photo_locations WHERE state='retained'`)).length;
  site.open(account, [['person', 'person'], ['person', 'none']]);
  await app.finish('collect', account);
  await server.database.save();
  const before = await known();

  // Photos that only the archive has afterwards, and a job that only the app knows.
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 3);
  const files = await server.files();
  await server.database.goBack();
  assert.ok((await known()) < files.size - 1, `the backup knew ${before} photos already`);
  await app.settle(account);
  await sleep(SETTLED);
  await app.finish('collect', account);
  const after = await server.files();
  for (const [path, sum] of files) if (!path.startsWith('.instagram-')) assert.equal(after.get(path), sum, `${path} was changed or is gone`);
}

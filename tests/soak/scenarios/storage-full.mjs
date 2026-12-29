import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'something else fills the photo storage, and later there is room again';
/** MiB of a storage in memory. With less than 256 left the server calls it full. */
export const room = 400;

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  await server.storage.fill();
  const saved = async () => [...(await server.files()).keys()].filter((path) => path !== 'movie.mkv').length;
  try {
    await sleep(30_000);
    const before = await saved();
    // The look at its room is the first thing that a server does. It has to start, too.
    await server.stop();
    await server.start();
    await sleep(60_000);
    const { problems } = await server.ask('status');
    assert.ok(problems.some(({ kind }) => kind === 'archive_full'), `the owner does not hear of it: ${JSON.stringify(problems)}`);
    assert.equal(await saved(), before, 'something was left in the full storage');
  } finally {
    await server.storage.empty();
  }
  assert.equal(await app.settle(account), undefined, 'the owner had to go on');
  assert.deepEqual(await server.givenUp(), []);
}

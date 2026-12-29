import assert from 'node:assert/strict';
import { closeSync, openSync, rmSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { sleep } from '../world/waiting.mjs';

export const title = 'something else fills the disk of the computer with the app, and later there is room again';
export const fillsDisk = true;

/** Writes until nothing fits any more, not even a small file. */
function fill(path) {
  const file = openSync(path, 'w', 0o600);
  try {
    for (const size of [1 << 24, 1 << 16, 1 << 12]) {
      const block = Buffer.alloc(size, 1);
      try {
        while (writeSync(file, block) === size);
      } catch (error) {
        if (error.code !== 'ENOSPC') throw error;
      }
    }
  } finally {
    closeSync(file);
  }
}

export async function run({ site, app, server, account, tell }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  const film = join(app.data, '..', 'movie.mkv');
  let run;
  try {
    fill(film);
    await sleep(90_000);
    ({ run } = await app.status());
    tell(`with a full disk: ${JSON.stringify(run)}`);
  } finally {
    rmSync(film, { force: true });
  }
  assert.deepEqual([run.state, run.situation], ['waiting', 'disk_full']);
  assert.equal(await app.settle(account), undefined, 'the owner had to go on');
  assert.deepEqual(await server.givenUp(), []);
}

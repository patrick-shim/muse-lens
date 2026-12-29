import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the disk of the database is full to the last byte, and later there is room again';
/** MiB of a disk in memory. */
export const databaseRoom = 700;

export async function run({ site, app, server, account, tell }) {
  site.open(account, Array.from({ length: 12 }, () => ['person', 'person', 'none']));
  await app.collectUntil(account, 1);
  await server.database.fill();
  await app.seesProblem('database_full');
  await server.database.useUpLog();
  await sleep(60_000);
  tell(`   the database ${(await server.database.empty()) ? 'had ended' : 'went on by itself'}`);
  await server.ready();
  assert.equal(await app.settle(account), undefined, 'the owner had to go on');
  assert.deepEqual(await server.givenUp(), []);
}

import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the photo storage is very slow, then hangs for minutes';
/** MiB of a storage of its own, which can hang. */
export const room = 400;
/** To let it hang takes rights over the computer that runs Docker. */
export const privileged = true;

export async function run({ site, app, server, account, random, tell }) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  const hang = async (milliseconds) => {
    await server.storage.hang();
    try { await sleep(milliseconds); } finally { await server.storage.goOn(); }
  };
  // Nearly each step of a photo has to wait for seconds, as while a NAS checks its disks.
  for (const end = Date.now() + 90_000; Date.now() < end;) {
    await hang(2_000 + random() * 6_000);
    await sleep(300);
  }
  tell('it was slow, and hangs now');
  await hang(180_000);
  assert.equal(await app.settle(account), undefined, 'the owner had to go on');
  assert.deepEqual(await server.givenUp(), []);
}

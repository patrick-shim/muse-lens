import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'the server is gone when the owner stops: once it is back the work is put aside, and nothing holds the owner on that profile';

/** The owner presses again, and need not wait until the server gives the work of a silent app away. */
const SOON = 30;

export async function run({ site, app, server, accounts, account }) {
  const other = accounts.find((each) => each !== account);
  for (const each of [account, other]) site.open(each, Array.from({ length: 4 }, () => ['person', 'person']));
  const idle = async () => (await app.status()).run.state === 'idle';

  await app.collectUntil(account, 1);
  await server.stop();
  await app.run(['stop']);
  await server.start();
  // Nothing else may wake the work up: only the same button again.
  await until('the work to be put aside', SOON, async () => {
    if (!(await idle())) await app.run(['stop']);
    return idle();
  }, 2_000);

  // The same for another profile that is chosen instead.
  await app.collectUntil(account, 1);
  await server.stop();
  await app.run(['pause']);
  await server.start();
  await until('the other profile to be collected', SOON, async () => (await app.run(['collect', other])).code === 0, 2_000);
  await app.finish('collect', other);
  await sleep(1_000);
  await app.finish('collect', account);
  assert.equal((await app.status()).engine.missed?.length ?? 0, 0);
}

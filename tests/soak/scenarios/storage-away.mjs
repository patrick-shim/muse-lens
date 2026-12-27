import { sleep } from '../world/waiting.mjs';

export const title = 'the photo storage is away for a while';

export async function run({ site, app, server, account, random, tell }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['none', 'person']]);
  await app.collectUntil(account, 1);
  server.storage.leave();
  try {
    await sleep(5_000 + random() * 40_000);
  } finally {
    server.storage.comeBack();
  }
  const why = await app.settle(account);
  if (why) tell(`   the owner had to go on: ${JSON.stringify(why.error ?? why)}`);
}

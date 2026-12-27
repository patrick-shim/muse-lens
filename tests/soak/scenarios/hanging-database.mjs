import { sleep } from '../world/waiting.mjs';

export const title = 'the database gives no answer for a while';

export async function run({ site, app, server, account, random, tell }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['none', 'person']]);
  await app.collectUntil(account, 1);
  await server.database.hang();
  try {
    await sleep(5_000 + random() * 25_000);
  } finally {
    await server.database.goOn();
  }
  const why = await app.settle(account);
  if (why) tell(`   the owner had to go on: ${JSON.stringify(why.error ?? why)}`);
}

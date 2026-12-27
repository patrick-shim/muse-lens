import { sleep } from '../world/waiting.mjs';

export const title = 'the database is killed in the middle, and comes back';

export async function run({ site, app, server, account, random }) {
  site.open(account, [['person', 'none'], ['person'], ['person', 'person'], ['person']]);
  await app.collectUntil(account, 1);
  await server.database.kill();
  await sleep(2_000 + random() * 20_000);
  await server.database.start();
  await app.settle(account);
}

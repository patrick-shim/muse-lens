import { sleep } from '../world/waiting.mjs';

export const title = 'the server is killed in the middle, and comes back';

export async function run({ site, app, server, account, random }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['none', 'person']]);
  await app.collectUntil(account, 1);
  await server.kill();
  await sleep(2_000 + random() * 20_000);
  await server.start();
  await app.settle(account);
}

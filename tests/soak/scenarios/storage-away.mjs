import { sleep } from '../world/waiting.mjs';

export const title = 'the photo storage is away for a while';

export async function run({ site, app, server, account, random }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['none', 'person']]);
  await app.collectUntil(account, 1);
  await server.storage.leave();
  try {
    await sleep(5_000 + random() * 145_000);
  } finally {
    await server.storage.comeBack();
  }
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
}

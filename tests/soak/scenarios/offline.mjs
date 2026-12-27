import { sleep } from '../world/waiting.mjs';

export const title = 'Instagram cannot be reached for a while';

export async function run({ site, app, account, random, tell }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['person', 'none']]);
  await app.collectUntil(account, 1);
  site.offline = true;
  await sleep(5_000 + random() * 25_000);
  site.offline = false;
  const why = await app.settle(account);
  if (why) tell(`   the owner had to go on: ${JSON.stringify(why.error ?? why)}`);
}

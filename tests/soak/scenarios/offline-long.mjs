import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'there is no way to Instagram for minutes, and the app goes on by itself';

export async function run({ site, app, account, random }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['person', 'none']]);
  await app.collectUntil(account, 1);
  site.offline = true;
  await sleep(180_000 + random() * 120_000);
  site.offline = false;
  assert.equal(await app.settle(account), undefined);
}

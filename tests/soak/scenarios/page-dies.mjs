import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the page of Instagram ends in the middle of the work, again and again: the app opens a new one and goes on by itself';

export async function run({ site, app, account, random }) {
  site.open(account, [['person', 'person'], ['person', 'none', 'person'], ['person'], ['person', 'person'], ['person'], ['person', 'person']]);
  await app.ask(['collect', account]);
  for (let time = 0; time < 3; time++) {
    await sleep(4_000 + random() * 25_000);
    if ((await app.status()).run.state !== 'working') break;
    await app.killPages();
  }
  assert.equal(await app.settle(account), undefined);
}

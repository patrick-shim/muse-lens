import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the page of Instagram ends just while a post opens: the post is left for later, and the app takes it by itself';

export async function run({ site, app, account, tell }) {
  site.open(account, [['person'], ['person', 'person'], ['person'], ['person']]);
  await app.ask(['collect', account]);
  // Twice in a row, so opening it once more on the spot does not help either.
  for (let time = 0; time < 2; time++) {
    const asked = site.asked.length;
    while (!site.asked.slice(asked).some(({ path }) => path.startsWith('/p/'))) await sleep(5);
    await app.killPages();
    tell(`    ended at ${site.asked.at(-1).path}`);
  }
  assert.equal(await app.settle(account), undefined);
}

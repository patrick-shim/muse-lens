import assert from 'node:assert/strict';
import { openings } from '../world/turns.mjs';

export const title = 'a computer loses its power in the middle, and another one brings its work to an end';

export async function run({ site, app, another, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person'], ['person', 'person']]);
  const began = site.asked.length;
  await app.collectUntil(account, 1);
  await app.kill();
  const second = await another();
  await second.finish('collect', account);
  // The first one comes back and still has notes about that work.
  await app.start();
  await app.settle(account);
  // What the first one had finished is not opened once more. Only the post that was open is.
  const again = [...openings(site, began)].filter(([, times]) => times > 1);
  assert.ok(again.length <= 1, `opened again: ${JSON.stringify(again)}`);
}

import assert from 'node:assert/strict';

export const title = 'the page of Instagram answers nothing any more: the app gives it up for a new one and goes on by itself';

export async function run({ site, app, account }) {
  site.open(account, [['person', 'person'], ['person', 'none'], ['person'], ['person', 'person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.freezePages();
  assert.equal(await app.settle(account), undefined);
}

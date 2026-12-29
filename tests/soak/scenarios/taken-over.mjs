export const title = 'a computer loses its power in the middle, and another one brings its work to an end';

export async function run({ site, app, another, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person'], ['person', 'person']]);
  await app.collectUntil(account, 1);
  await app.kill();
  const second = await another();
  await second.finish('collect', account);
  // The first one comes back and still has notes about that work.
  await app.start();
  await app.settle(account);
}

export const title = 'the app is killed in the middle, and started again';

export async function run({ site, app, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person']]);
  await app.collectUntil(account, 1);
  await app.kill();
  await app.start();
  await app.finish('collect', account);
}

export const title = 'paused in the middle, and resumed';

export async function run({ site, app, account }) {
  site.open(account, [['person'], ['person', 'person'], ['none'], ['person']]);
  await app.collectUntil(account, 1);
  await app.ask(['pause']);
  await app.finish('resume');
}

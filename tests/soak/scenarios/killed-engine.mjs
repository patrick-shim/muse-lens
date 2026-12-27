export const title = 'the engine breaks down in the middle, and the owner starts again';

export async function run({ site, app, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person']]);
  await app.collectUntil(account, 1);
  await app.killEngine();
  await app.told('engine_ended');
  await app.finish('collect', account);
}

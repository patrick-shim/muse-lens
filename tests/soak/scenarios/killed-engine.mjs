export const title = 'the engine breaks down in the middle, and the collection goes on by itself';

export async function run({ site, app, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person']]);
  await app.collectUntil(account, 1);
  await app.killEngine();
  await app.told('engine_again');
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
}

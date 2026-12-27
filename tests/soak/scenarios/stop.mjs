export const title = 'stopped for another profile, and taken up again later';

export async function run({ site, app, account, other }) {
  site.open(account, [['person'], ['person', 'none'], ['person'], ['person']]);
  site.open(other, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the work to be put aside', 60);
  await app.finish('collect', other);
  await app.finish('collect', account);
}

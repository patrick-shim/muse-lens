export const title = 'two computers collect at the same time: never the same profile, and a photo that both find is kept once';

export async function run({ site, app, another, account, other }) {
  const second = await another();
  site.open(account, [['person', 'person'], ['person', 'none'], ['person'], ['person', 'unsure'], ['person']]);
  site.open(other, [['person'], ['person', 'none', 'person'], ['person']]);
  for (const post of site.accounts.get(account).slice(0, 2)) site.again(post, other);
  await app.collectUntil(account, 1);

  // The owner forgot that the first one is at it. The second one says so, and lets go when asked.
  await second.ask(['collect', account]);
  await second.told('other_computer', 120);
  await second.ask(['stop']);
  await second.reached((run) => run.state === 'idle', 'the work to be put aside', 60);

  await second.finish('collect', other);
  await app.settle(account);
}

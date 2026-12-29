import assert from 'node:assert/strict';

export const title = 'all profiles are stopped, each is collected alone, and then all again with a new post for each';

export async function run({ site, app, accounts, random }) {
  for (const account of accounts) site.open(account, [['person'], ['person', 'none']]);
  // Before its first job, in the middle of one, or when that one is as good as done.
  await app.ask(['collect', '--all']);
  if (random() < 0.7) await app.reached((run) => run.postsDone >= 1 + Math.round(random()), 'a finished post');
  await app.ask(['stop']);
  await app.reached((run) => !['working', 'waiting'].includes(run.state), 'the stop');
  for (const account of accounts) await app.finish('collect', account);
  for (const account of accounts) site.open(account, [['person']]);
  const before = site.asked.length;
  await app.finish('collect', '--all');
  for (const account of accounts)
    assert.ok(site.asked.slice(before).some(({ path }) => path.includes(account)), `${account} was not looked at`);
}

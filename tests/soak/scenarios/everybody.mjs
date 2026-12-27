export const title = 'work over all profiles is paused, and goes on in an app that was started again';

export async function run({ site, app, accounts, random }) {
  for (const account of accounts) site.open(account, [['person'], ['person', 'none']]);
  await app.ask(['collect', '--all']);
  await app.reached((run) => run.state === 'working' && run.postsDone >= 1, 'a finished post');
  await app.ask(['pause']);
  // The work stays the current one of this computer, and the next start has to read it.
  if (random() < 0.5) await app.quit();
  else await app.kill();
  await app.start();
  await app.finish('resume');
}

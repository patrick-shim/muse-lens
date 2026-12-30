import { sleep } from '../world/waiting.mjs';

export const title = 'the computer is restarted: the app goes on by itself, also with the next of several profiles, unless its owner had paused it';

/** The system closes the app properly, and starts it again. Nobody presses anything. */
async function restarts(app) {
  await app.quit();
  await sleep(2_000);
  await app.start();
}

export async function run({ site, app, account, other }) {
  // An earlier scenario may have chosen otherwise.
  await app.ask(['auto-resume', 'on']);
  const done = (what) => app.reached((run) => run.state === 'done', what, 400);
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person']]);
  await app.collectUntil(account, 1);
  await restarts(app);
  await done('the end of work that goes on by itself');

  site.open(account, [['person'], ['person']]);
  site.open(other, [['person'], ['person']]);
  await app.ask(['collect', account, other]);
  await app.reached((run) => run.state === 'working' && run.postsDone >= 1, 'a finished post of the first');
  await restarts(app);
  await app.reached((run) => run.state === 'working', 'the work after the restart', 120);
  await done('the end of both profiles');
  const { chosen } = (await app.status()).engine;
  if (!chosen?.over || chosen.all !== 2) throw new Error(`not both had their turn: ${JSON.stringify(chosen)}`);

  site.open(account, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.ask(['pause']);
  await app.reached((run) => run.state === 'paused', 'the pause', 60);
  await restarts(app);
  await app.reached((run) => run.state === 'paused', 'the paused work', 60);
  await sleep(20_000);
  const { run } = await app.status();
  if (run.state !== 'paused') throw new Error(`work that its owner paused is ${run.state} after a restart`);
  await app.finish('resume');
}

import assert from 'node:assert/strict';

export const title = 'two computers collect from the profiles that were chosen on each, and one of them is wanted on both';

export async function run({ site, app, another, accounts }) {
  const [one, two, three] = accounts;
  const second = await another();
  site.open(one, Array.from({ length: 6 }, () => ['person', 'person']));
  for (const account of [two, three]) site.open(account, [['person'], ['person', 'none'], ['person']]);
  await app.ask(['collect', one, three]);
  await app.reached((run) => run.state === 'working' && run.postsDone >= 1, 'a finished post');
  // The first computer is at it, so the second one refuses that choice as a whole, and takes what is free.
  const { code } = await second.run(['collect', one, two]);
  assert.notEqual(code, 0, 'a profile that another computer collects from was taken');
  await second.ask(['collect', two]);

  // The app is killed in the middle, and goes on by itself, also with those that are left.
  await app.kill();
  await app.start();
  await app.reached((run) => run.state === 'working', 'the work after the app was killed', 120);
  await app.reached((run) => run.state === 'done', 'the end of both profiles', 600);
  const { at, all, over, missed } = (await app.status()).engine.chosen;
  assert.deepEqual({ at, all, over, missed }, { at: 2, all: 2, over: true, missed: [] });
  await second.reached((run) => run.state === 'done', 'the end at the second computer', 600);
}

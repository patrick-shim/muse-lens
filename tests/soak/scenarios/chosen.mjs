import assert from 'node:assert/strict';

export const title = 'two computers collect from the profiles that were chosen on each, and one of them is chosen on both';

export async function run({ site, app, another, accounts }) {
  const [one, two, three] = accounts;
  const second = await another();
  site.open(one, Array.from({ length: 6 }, () => ['person', 'person']));
  for (const account of [two, three]) site.open(account, [['person'], ['person', 'none'], ['person']]);
  await app.ask(['collect', one, three]);
  await app.reached((run) => run.state === 'working' && run.postsDone >= 1, 'a finished post');
  // The first computer is at it, so the second one goes on to its next and says so at the end.
  await second.finish('collect', one, two);
  const { run, engine } = await second.status();
  assert.equal(run.state, 'done');
  assert.deepEqual([engine.chosen, engine.missed], [{ at: 2, all: 2, over: true }, [{ name: one, situation: 'other_computer' }]]);

  // The app is closed in the middle, and those that are left are still chosen.
  await app.kill();
  await app.start();
  await app.finish('resume');
  assert.deepEqual((await app.status()).engine.chosen, { at: 2, all: 2, over: true });
}

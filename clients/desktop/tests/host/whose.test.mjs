/** Whose a profile is says only the owner, and only by going on while they are asked about it. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AppSettings } from '../../out/test/app-settings.mjs';
import { EngineBackend } from '../../out/test/engine-backend.mjs';
import { Own } from '../../out/test/own.mjs';
import { fixture, parseCommand, recovery, settled } from './controller-world.mjs';
import { app, everyProfile, hour, job, lost } from './pace-world.mjs';

const asks = () => lost('profile_replaced');
const work = { campaignId: job.campaign_id, profile: job.profile_username };

/** The app as it opens after it was cut off in the middle of its work. */
async function whole(t, results, current = job) {
  let backend;
  const a = app(t, { current, results, publish: (state) => backend?.publish(state) });
  const settings = new AppSettings();
  settings.change('auto_resume', true);
  const own = new Own();
  own.change({ working: true });
  backend = new EngineBackend({ own, settings });
  backend.host = { setHandsOn() {}, controller: a.controller };
  t.after(async () => {
    await a.controller.close();
    backend.close();
    a.time.ends();
  });
  await a.open();
  await a.time.advance(30_000);
  await a.settle();
  return { ...a, backend, own };
}

test('work that is taken up by itself says nothing about whose it is, and the question stays', async (t) => {
  const { backend, own, runs, time, settle } = await whole(t, [asks(), null]);
  assert.deepEqual(runs(), [work]);
  assert.deepEqual([backend.view().run.state, backend.view().run.situation], ['needs_you', 'profile_replaced']);
  // Nothing tries it again without the owner.
  await time.advance(5 * hour);
  assert.equal(runs().length, 1);
  assert.equal(own.state.working, false);
  // The button of the screen, and `muselens app resume`, are the answer.
  assert.equal((await backend.command({ type: 'resume' })).ok, true);
  await settle();
  assert.deepEqual(runs().slice(1), [{ ...work, asked: true, sameProfile: job.profile_username }]);
});

test('no other way to go on answers the question', async (t) => {
  const { backend, runs, settle } = await whole(t, [asks(), asks(), asks()]);
  assert.equal((await backend.command({ type: 'collect' })).ok, true);
  await settle();
  await backend.collectAll();
  await settle();
  assert.deepEqual(runs(), [work, { ...work, asked: true }, { ...work, asked: true }]);
  assert.equal(backend.view().run.situation, 'profile_replaced');
});

test('going on after another end is no answer, not even to a question of before', async (t) => {
  const { backend, runs, settle } = await whole(t, [lost('page_changed'), asks(), null]);
  for (let i = 0; i < 2; i++) {
    await backend.command({ type: 'resume' });
    await settle();
  }
  assert.deepEqual(runs().map(({ sameProfile }) => sameProfile), [undefined, undefined, job.profile_username]);
});

test('in a run over all the answer names the profile that was asked about', async (t) => {
  const { backend, controller, runs, settle } = await whole(t, [asks(), asks()], everyProfile);
  // The engine tells of whom the run is.
  controller.state.run.progress = { profile: 'sample.one' };
  backend.publish(controller.state);
  await backend.command({ type: 'resume' });
  await settle();
  assert.deepEqual(runs(), [{ campaignId: job.campaign_id }, { campaignId: job.campaign_id, asked: true, sameProfile: 'sample.one' }]);
});

test('the word reaches the engine, and what goes on by itself cannot have it', async () => {
  const world = await fixture({ current: recovery, runResults: [{ fixtureEnds: 'profile_replaced' }, null] });
  try {
    await world.refresh();
    for (const request of [{ type: 'resume' }, { type: 'resume', asked: true, sameProfile: 'alpha_profile' }]) {
      assert.equal((await world.controller.execute(request)).ok, true);
      await settled(world.controller);
    }
    const [first, second] = await world.runArguments();
    assert.deepEqual(['--same-profile', '--asked-by'].filter((word) => first.includes(word)), []);
    assert.deepEqual(second.slice(-4), ['--same-profile', 'alpha_profile', '--asked-by', 'owner']);
  } finally {
    await world.close();
  }
  for (const sameProfile of [undefined, 7, 'Not A Name']) assert.throws(() => parseCommand({ type: 'resume', sameProfile }));
  assert.throws(() => parseCommand({ type: 'start', sameProfile: 'alpha_profile' }));
  for (const type of ['start', 'resume']) assert.throws(() => parseCommand({ type, asked: false }));
});

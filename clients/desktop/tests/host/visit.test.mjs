/** A visit takes one share of its profile. It stays a visit through its rests and a close of the app, until something else is chosen. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { engineArguments } from '../../out/test/host/engine/arguments.mjs';
import { fixture, parseCommand, recovery, settled } from './controller-world.mjs';
import { app, job, minute, paused } from './pace-world.mjs';

const work = { campaignId: job.campaign_id, profile: job.profile_username };

test('a visit goes on as one after its rests, also when the app was closed in one', async (t) => {
  const files = new Map();
  let a = app(t, { files, results: [paused('pace_rest', 60), paused('pace_rest', 60), null] });
  await a.open();
  assert.equal((await a.controller.execute({ type: 'resume', visit: true })).ok, true);
  await a.settle();
  await a.time.advance(minute + 5_000);
  await a.settle();
  assert.deepEqual(a.runs(), [{ ...work, visit: true }, { ...work, expectedJobId: job.job_id, visit: true }]);
  await a.controller.close();
  a.time.ends();
  const { current, results } = a.state;
  a = app(t, { current, files, results });
  await a.open();
  await a.time.advance(2 * minute);
  await a.settle();
  assert.deepEqual(a.runs(), [{ ...work, expectedJobId: job.job_id, visit: true }]);
  assert.deepEqual(a.state.results, []);
  await a.controller.close();
  a.time.ends();
});

test('a visit that has just begun is kept as one, and what it leaves is not kept for an app of before', async (t) => {
  const files = new Map();
  let a = app(t, { current: null, files, results: [{}, null] });
  await a.open();
  assert.equal((await a.controller.execute({ type: 'select-profile', username: 'fixture_profile' })).ok, true);
  assert.equal((await a.controller.execute({ type: 'start', visit: true })).ok, true);
  await a.settle();
  // The app closes before it has asked the server what is unfinished.
  await a.controller.close();
  a.time.ends();
  const [kept] = [...files.values()].map((text) => JSON.parse(text)).filter((one) => 'progress' in one);
  assert.equal(kept.visit, true);
  assert.equal(Object.hasOwn(kept.progress ?? {}, 'posts_left'), false);
  const { results } = a.state;
  a = app(t, { current: { ...job, profile_username: 'fixture_profile' }, files, results });
  await a.open();
  await a.controller.execute({ type: 'resume' });
  await a.settle();
  assert.equal(a.runs().at(-1).visit, true);
  await a.controller.close();
  a.time.ends();
});

test('the owner goes on with a visit as one, and work that never was one stays whole', async (t) => {
  const a = app(t, { results: [paused('pace_rest', 60), paused('pace_rest', 60), null] });
  await a.open();
  await a.controller.execute({ type: 'resume', visit: true });
  await a.settle();
  // The owner does not wait for the rest to end.
  await a.controller.execute({ type: 'stop' });
  await a.settle();
  await a.controller.execute({ type: 'resume', asked: true });
  await a.settle();
  assert.deepEqual(a.runs()[1], { ...work, asked: true, visit: true });
  await a.controller.close();
  a.time.ends();
  const whole = app(t, { results: [paused('pace_rest', 60), null] });
  await whole.open();
  await whole.resume();
  await whole.time.advance(2 * minute);
  await whole.settle();
  assert.deepEqual(whole.runs().map(({ visit }) => visit), [undefined, undefined]);
  await whole.controller.close();
  whole.time.ends();
});

test('the engine hears of a visit at a run and at a new try, and of nothing else', async () => {
  const world = await fixture({ current: recovery, runResults: [{ fixtureEnds: 'profile_replaced' }, null, null] });
  try {
    await world.refresh();
    for (const request of [{ type: 'resume' }, { type: 'resume', visit: true }]) {
      assert.equal((await world.controller.execute(request)).ok, true);
      await settled(world.controller);
    }
    const [first, second] = await world.runArguments();
    assert.equal(first.includes('--as'), false);
    assert.deepEqual(second.slice(-2), ['--as', 'visit']);
  } finally {
    await world.close();
  }
  for (const type of ['start', 'resume']) {
    assert.doesNotThrow(() => parseCommand({ type, visit: true }));
    for (const visit of [false, 1, 'visit', undefined]) assert.throws(() => parseCommand({ type, visit }), String(visit));
  }
  for (const type of ['stop', 'restore', 'select-profile', 'save-current']) assert.throws(() => parseCommand({ type, visit: true }), type);
});

test('only a run and a new try can be a visit', () => {
  const at = process.platform === 'win32' ? 'C:\\operations\\bootstrap.json' : '/operations/bootstrap.json';
  const ids = { expectedCampaignId: job.campaign_id, expectedJobId: job.job_id };
  assert.deepEqual(engineArguments('run', at, { profile: 'sample.account', visit: true }).slice(3), ['--profile', 'sample.account', '--as', 'visit']);
  assert.deepEqual(engineArguments('run', at, { ...work, expectedJobId: job.job_id, visit: true }).slice(-2), ['--as', 'visit']);
  assert.deepEqual(engineArguments('run', at, { ...work, asked: true, visit: true }).slice(-4), ['--asked-by', 'owner', '--as', 'visit']);
  assert.deepEqual(engineArguments('retry', at, { ...ids, visit: true }).slice(-2), ['--as', 'visit']);
  assert.equal(engineArguments('run', at, { profile: 'sample.account' }).includes('--as'), false);
  for (const visit of [false, 'visit', 1]) assert.throws(() => engineArguments('run', at, { profile: 'sample.account', visit }), (error) => error.code === 'configuration');
  for (const [mode, input] of [['check', {}], ['profiles', {}], ['enroll', {}], ['save-run', ids], ['restore-run', ids]])
    assert.throws(() => engineArguments(mode, at, { ...input, visit: true }), (error) => error.code === 'configuration', mode);
});

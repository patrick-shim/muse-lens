import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ofScripts } from './system.mjs';

const { KeptRun } = await ofScripts('src/host/controller/kept-run.ts');
const { RecoveryView } = await ofScripts('src/host/controller/recovery.ts');

const work = {
  campaign_id: '11111111-1111-4111-8111-111111111111',
  job_id: '22222222-2222-4222-8222-222222222222',
  profile_username: 'sample.account',
  disposition: 'resumable',
};
const other = { ...work, campaign_id: '33333333-3333-4333-8333-333333333333', job_id: '44444444-4444-4444-8444-444444444444' };
const profiles = [{ username: 'sample.account' }];
const fresh = () => ({
  mode: 'one',
  selectedProfile: '',
  profiles,
  recovery: { current: null, saved: [], canSave: false },
  run: { phase: 'idle', message: '', startedAt: null, updatedAt: null, progress: null },
});

/** The app is closed with this run, begins again, and hears from the server what is kept there. */
function afterClosing(run, now = work) {
  let file = null;
  const files = { read: () => structuredClone(file), write: (_, value) => (file = JSON.parse(JSON.stringify(value))) };
  const open = (state) => new KeptRun(state, { lastSlowDown: null }, files, '/nowhere', { remember() {}, toKeep: () => null }, () => {});
  const before = fresh();
  before.recovery.current = work;
  Object.assign(before.run, { startedAt: 'then', message: 'why' }, run);
  open(before).close();
  const state = fresh();
  const kept = open(state);
  kept.restore();
  assert.equal(state.storageWarning, undefined);
  const atOnce = [state.run.phase, state.run.situation];
  const previous = state.recovery.current;
  state.recovery.current = now;
  new RecoveryView(state).show({ profiles, recovery: now, saved_runs: [], can_save_current: true }, previous);
  return [atOnce, [state.run.phase, state.run.situation]];
}

test('work that stands still for its owner still says why after the app began again', () => {
  const asks = ['needs_attention', 'other_login'];
  assert.deepEqual(afterClosing({ phase: 'needs_attention', situation: 'other_login' }), [asks, asks]);
  assert.deepEqual(afterClosing({ phase: 'failed', situation: 'detector_broken' })[1], ['failed', 'detector_broken']);
});

test('what the owner paused, and other work, is only paused after the app began again', () => {
  const paused = ['paused', undefined];
  assert.deepEqual(afterClosing({ phase: 'paused' }), [paused, paused]);
  assert.deepEqual(afterClosing({ phase: 'needs_attention', situation: 'paused' }), [paused, paused]);
  assert.deepEqual(afterClosing({ phase: 'working', situation: 'sign_in' }), [paused, paused]);
  // Meanwhile it was given to other work.
  assert.deepEqual(afterClosing({ phase: 'needs_attention', situation: 'other_login' }, other)[1], paused);
});

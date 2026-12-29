import { test } from 'node:test';
import assert from 'node:assert/strict';
import { RecoveryView } from '../../out/test/host/controller/recovery.mjs';
import { ofScripts } from './system.mjs';

const { Endings } = await ofScripts('src/host/controller/ending.ts');

const work = { profile_username: 'sample.account', campaign_id: 'c1', job_id: 'j1', disposition: 'resumable' };
const catalog = (more) => ({ profiles: [{ username: 'sample.account' }], recovery: null, saved_runs: [], can_save_current: false, ...more });
/** Stopped work that was gone on with, and how that run ended. */
function after(run, next) {
  const state = { mode: 'one', selectedProfile: 'sample.account', profiles: catalog().profiles, run: { phase: 'idle', message: '', startedAt: null, updatedAt: null, progress: null } };
  const view = new RecoveryView(state);
  view.show(catalog({ recovery: work, can_save_current: true }), null);
  assert.equal(state.run.phase, 'paused');
  state.run = { startedAt: 'then', updatedAt: 'now', progress: null, message: 'why', ...run };
  view.show(catalog(next), work);
  return [state.run.phase, state.run.situation];
}

test('why the work ended stays when the server keeps nothing of it any more', () => {
  const ended = { phase: 'needs_attention', situation: 'profile_private' };
  assert.deepEqual(after(ended), ['needs_attention', 'profile_private']);
  assert.deepEqual(after({ phase: 'failed', situation: 'problem' }), ['failed', 'problem']);
  // Put aside, or paused by the owner, there is nothing to tell.
  assert.deepEqual(after(ended, { saved_runs: [work] }), ['idle', undefined]);
  assert.deepEqual(after({ phase: 'needs_attention', situation: 'paused' }), ['idle', undefined]);
  assert.deepEqual(after({ phase: 'paused' }), ['idle', undefined]);
  assert.deepEqual(after({ phase: 'completed' }), ['completed', undefined]);
});

test('what the engine says of an answer that it could not read is what the owner hears', async () => {
  const run = {};
  const state = { connection: {}, run };
  const browser = { rateLimitResponse: () => null, endInvocation() {} };
  const waiting = { epoch: 1, untouched: () => false, release() {} };
  const endings = new Endings({ state, browser, waiting, bootstrap: '/nowhere', event() {} });
  const end = (more) => ({ stopped: false, transportValid: true, exitCode: 1, catalog: null, result: { ok: false, summary: {}, ...more } });
  // The sentence is for the log, and decides nothing.
  const words = 'The API or local recovery state did not satisfy the required client protocol.';
  endings.look('profiles', end({ message: words, situation: 'problem' }));
  assert.equal(state.connection.situation, 'problem');
  for (const mode of ['profiles', 'check', 'enroll']) {
    endings.look(mode, end({ message: 'It could not be read.', situation: 'server_unread' }));
    assert.equal(state.connection.situation, 'server_unread');
  }
  endings.look('check', { ...end({ message: 'x', situation: 'problem' }), transportValid: false });
  assert.equal(state.connection.situation, 'server_unread');
  const ends = (more) => endings.run({}, end(more), { automatic: null, epoch: 1, preservedRun: run }, {});
  await ends({ message: 'x', situation: 'server_unread', misfit: 'JobStatusResponse.state:enum' });
  assert.deepEqual([run.situation, run.misfit], ['server_unread', 'JobStatusResponse.state:enum']);
  await ends({ message: 'x', situation: 'problem' });
  assert.equal(run.misfit, undefined);
});

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { menuEntries } from '../out/test/presentation.mjs';
import { parseCommand } from '../out/test/commands.mjs';

const progress = {
  profile: 'demo_haru', scope_total: 40, posts_processed: 10, history_terminal: 2,
  human: 20, uncertain: 1, non_human: 5, saved: 18, filtered: 5, pending: 3, failed: 1,
};
const state = (more = {}) => ({
  version: '0.00.10',
  connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true },
  profiles: [{ username: 'demo_haru' }],
  selectedProfile: 'demo_haru',
  mode: 'one',
  recovery: { current: null, saved: [], canSave: false },
  run: { phase: 'idle', startedAt: null, progress: null },
  preferences: { theme: 'system' },
  activity: [],
  browser: { address: '' },
  ...more,
});
const current = { profile_username: 'demo_haru', campaign_id: 'c1', job_id: 'j1', disposition: 'resumable' };
const stopped = { current, saved: [], canSave: true };

test('each state of the engine shows as what it is', () => {
  const show = (run, recovery) => viewFromState(state({ run: { startedAt: null, progress, ...run }, ...(recovery ? { recovery } : {}) })).run;
  assert.equal(show({ phase: 'working' }).state, 'working');
  assert.deepEqual([show({ phase: 'working' }).postsDone, show({ phase: 'working' }).postsTotal], [12, 40]);
  assert.equal(show({ phase: 'paused' }, stopped).state, 'paused');
  assert.equal(show({ phase: 'idle' }, stopped).state, 'paused');
  const wait = show({ phase: 'paused', retryAt: '2030-01-01T00:00:00Z' }, stopped);
  assert.deepEqual([wait.state, wait.situation], ['waiting', 'too_many_requests']);
  for (const [waitReason, situation] of [['pace_limit', 'pace_day'], ['pace_rest', 'rest'], ['pace_slow_down', 'too_many_requests']])
    assert.equal(show({ phase: 'paused', retryAt: '2030-01-01T00:00:00Z', waitReason }, stopped).situation, situation);
  assert.equal(show({ phase: 'paused', retryAt: new Date(Date.now() + 40 * 60_000).toISOString(), waitReason: 'pace_limit' }, stopped).situation, 'pace');
  assert.equal(show({ phase: 'starting', claimWait: 'claim_archive_unavailable' }).situation, 'storage_away');
  // The computer may sleep while it waits for the server, so this must not count as work.
  const away = show({ phase: 'working', claimWait: 'server_unreachable' });
  assert.deepEqual([away.state, away.situation], ['waiting', 'server_away']);
  assert.equal(show({ phase: 'failed' }).state, 'needs_you');
  assert.equal(show({ phase: 'completed' }).state, 'done');
});

test('an unknown total is not zero', () => {
  const view = viewFromState(state({ run: { phase: 'working', startedAt: null, progress: { ...progress, scope_total: null } } }));
  assert.equal(view.run.postsTotal, undefined);
});

test('requests of the screen become requests of the host', () => {
  const idle = state();
  const held = state({ recovery: stopped });
  assert.deepEqual(hostCommands(idle, { type: 'collect' }), [{ type: 'start' }]);
  assert.deepEqual(hostCommands(held, { type: 'collect' }), [{ type: 'resume' }]);
  const resting = state({ recovery: stopped, run: { ...held.run, retryAt: new Date().toISOString() } });
  for (const type of ['pause', 'cancel-wait']) {
    assert.deepEqual(hostCommands(resting, { type }), [{ type: 'stop' }]);
    assert.deepEqual(hostCommands(held, { type }), []);
  }
  assert.deepEqual(hostCommands(state({ run: { ...held.run, phase: 'working' } }), { type: 'pause' }), [{ type: 'stop' }]);
  assert.deepEqual(hostCommands(held, { type: 'retry' }), [{ type: 'retry', campaignId: 'c1', jobId: 'j1' }]);
  assert.deepEqual(hostCommands(idle, { type: 'retry' }), []);
});

test('the menu keeps its rules with stopped work', () => {
  const view = viewFromState(state({ recovery: stopped }));
  const entries = menuEntries(view);
  assert.ok(entries.length <= 8);
  assert.ok(entries.some((e) => e.action === 'resume'));
});

test('the new requests are checked too', () => {
  assert.ok(parseCommand({ type: 'enroll', code: 'abc', computer: 'Mac' }));
  assert.ok(parseCommand({ type: 'select-profile', name: 'demo_haru' }));
  assert.equal(parseCommand({ type: 'enroll', code: '', computer: 'Mac' }), undefined);
  assert.equal(parseCommand({ type: 'restore' }), undefined);
});

test('continue is offered only for work that can continue, and the host is quoted', () => {
  const failed = state({
    recovery: { current: { ...current, disposition: 'retryable_failed' }, saved: [], canSave: true },
    run: { phase: 'needs_attention', message: 'Restart required', startedAt: null, progress: null },
  });
  const view = viewFromState(failed);
  assert.equal(view.engine.unfinished.canResume, false);
  assert.equal(view.engine.unfinished.canRetry, true);
  // An English message of the host never reaches the screen.
  assert.deepEqual([view.run.state, view.run.situation], ['needs_you', 'problem']);
  assert.doesNotMatch(JSON.stringify(view), /Restart/);
  assert.deepEqual(hostCommands(failed, { type: 'check-connection' }), [{ type: 'check-connection' }]);
});

test('why the work stands still is told by its name, and a stop of the owner is only a pause', () => {
  const ended = (situation) => viewFromState(state({ run: { phase: 'needs_attention', message: 'x', situation, startedAt: null, progress: null } })).run;
  assert.deepEqual([ended('disk_full').state, ended('disk_full').situation], ['needs_you', 'disk_full']);
  assert.deepEqual([ended('paused').state, ended('paused').situation], ['paused', undefined]);
  const joining = (situation) => viewFromState(state({ connection: { phase: 'error', message: 'x', bootstrapSelected: false, ...(situation ? { situation } : {}) } })).engine.joining.problem;
  assert.match(joining('connection_refused'), /새 코드/);
  assert.match(joining('disk_full'), /남은 공간이 없습니다/);
  assert.match(joining(), /연결하지 못했습니다/);
  const lost = viewFromState(state({ connection: { phase: 'error', message: 'x', bootstrapSelected: true, situation: 'server_lost' } })).engine;
  assert.deepEqual([lost.connection, lost.trouble], ['problem', 'server_lost']);
});

test('the version of the server shows once it is connected, and a strange answer does not', async (t) => {
  let answer = '{"status":"ok","version":"0.00.12"}';
  const server = createServer((request, reply) => reply.end(request.url === '/healthz' ? answer : ''));
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  t.after(() => server.close());
  const address = `http://127.0.0.1:${server.address().port}`;
  const backend = new EngineBackend();
  const connect = async () => {
    backend.publish(state({ connection: { phase: 'checking', server: address, bootstrapSelected: true } }));
    const told = new Promise((done) => {
      const stop = backend.subscribe(() => {
        if (++seen === 2) done(stop());
      });
      let seen = 0;
    });
    backend.publish(state({ connection: { phase: 'ready', server: address, bootstrapSelected: true } }));
    await told;
    return backend.view().serverVersion;
  };
  assert.equal(await connect(), '0.00.12');
  answer = '{"version":"<b>"}';
  assert.equal(await connect(), undefined);
});

test('a rest is only ended by cancelling it, and a stop only ends a run', async (t) => {
  const asked = [];
  const now = state({ recovery: stopped, run: { phase: 'paused', message: '', startedAt: null, progress: null, retryAt: new Date(Date.now() + 60_000).toISOString() } });
  const backend = new EngineBackend();
  t.after(() => backend.close());
  backend.host = {
    controller: { state: now, busy: false, execute: async (request) => (asked.push(request.type), { ok: true, message: '' }) },
    setHandsOn() {},
  };
  for (const command of [{ type: 'select-profile', name: 'demo_mina' }, { type: 'all-profiles' }, { type: 'collect' }, { type: 'resume' }, { type: 'retry' }])
    assert.equal((await backend.command(command)).code, 'refused', command.type);
  assert.deepEqual(asked, []);
  assert.equal((await backend.command({ type: 'cancel-wait' })).ok, true);
  delete now.run.retryAt;
  for (const type of ['cancel-wait', 'pause']) assert.equal((await backend.command({ type })).code, 'nothing_to_do', type);
  assert.deepEqual(asked, ['stop']);
});

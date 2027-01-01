import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { menuEntries } from '../out/test/presentation.mjs';
import { Own } from '../out/test/own.mjs';
import { apart } from '../out/test/versions.mjs';
import { collecting } from '../out/test/collecting.mjs';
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
  preferences: { extensiveTracing: false },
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
  // A computer where nobody was chosen yet shows all profiles as the choice, and collects them.
  assert.deepEqual(hostCommands({ ...idle, mode: 'one', selectedProfile: '' }, { type: 'collect' }), [{ type: 'set-mode', mode: 'all' }, { type: 'start' }]);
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
  assert.deepEqual(parseCommand({ type: 'enroll-stop' }), { type: 'enroll-stop' });
  assert.deepEqual(hostCommands(state(), { type: 'enroll-stop' }), [{ type: 'stop-enroll' }]);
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
  // To collect means to begin again here, also when it was asked for on a schedule or by a command.
  assert.deepEqual(hostCommands(failed, { type: 'collect' }), hostCommands(failed, { type: 'retry' }));
});

test('why the work stands still is told by its name, and a stop of the owner is only a pause', () => {
  const ended = (situation) => viewFromState(state({ run: { phase: 'needs_attention', message: 'x', situation, startedAt: null, progress: null } })).run;
  assert.deepEqual([ended('disk_full').state, ended('disk_full').situation], ['needs_you', 'disk_full']);
  assert.deepEqual([ended('paused').state, ended('paused').situation], ['paused', undefined]);
  const joining = (situation) => viewFromState(state({ connection: { phase: 'error', message: 'x', bootstrapSelected: false, ...(situation ? { situation } : {}) } })).engine.joining.problem;
  assert.match(joining('connection_refused'), /서버 주소/);
  assert.match(joining('disk_full'), /남은 공간이 없습니다/);
  assert.match(joining(), /연결하지 못했습니다/);
  // One that is connected is asked to connect again only where nothing else helps.
  const again = (connection) => viewFromState(state({ connection: { message: 'x', server: 'http://nas.home:8081', bootstrapSelected: true, ...connection } })).engine.joining;
  assert.equal(again({ phase: 'ready' }).needed, false);
  assert.equal(again({ phase: 'error', situation: 'server_lost' }).needed, false);
  assert.equal(again({ phase: 'error', situation: 'connection_refused' }).needed, true);
  const waits = again({ phase: 'enrolling', digits: '042917' });
  assert.deepEqual([waits.busy, waits.digits, waits.server], [true, '042917', 'http://nas.home:8081']);
  const stops = again({ phase: 'enrolling', digits: '042917', givingUp: true });
  assert.deepEqual([stops.digits, stops.givingUp], [undefined, true]);
  const stands = again({ phase: 'ready', refusal: 'connection_code' });
  assert.deepEqual([stands.needed, /서버 주소를 읽지 못했습니다/.test(stands.problem)], [false, true]);
  assert.match(again({ phase: 'error', situation: 'connection_refused', refusal: 'connection_expired' }).problem, /10분/);
  const lost = viewFromState(state({ connection: { phase: 'error', message: 'x', bootstrapSelected: true, situation: 'server_lost' } })).engine;
  assert.deepEqual([lost.connection, lost.trouble], ['problem', 'server_lost']);
});

test('the version of the server shows once it is connected, and a strange answer does not', async (t) => {
  let answer = '{"status":"ok","version":"0.00.12"}';
  const address = 'http://nas.home:8081';
  const backend = new EngineBackend({ askVersion: async () => ({ status: 200, body: JSON.parse(answer) }) });
  t.after(() => backend.close());
  const connect = async () => {
    backend.publish(state({ connection: { phase: 'checking', server: address, bootstrapSelected: true } }));
    backend.publish(state({ connection: { phase: 'ready', server: address, bootstrapSelected: true } }));
    await new Promise((done) => setTimeout(done, 10));
    return [backend.view().serverVersion, backend.view().databaseVersion];
  };
  // A server from before the three versions tells its own only.
  assert.deepEqual(await connect(), ['0.00.12', undefined]);
  answer = '{"version":"0.00.16","database":4}';
  assert.deepEqual(await connect(), ['0.00.16', 4]);
  assert.equal(backend.view().serverMade, undefined);
  answer = '{"version":"0.00.25","build":168,"made":"2026-12-29T00:12:00Z"}';
  await connect();
  assert.deepEqual([backend.view().serverBuild, backend.view().serverMade], [168, Date.UTC(2026, 11, 29, 0, 12)]);
  answer = '{"version":"<b>","build":"9","made":"soon","database":"4"}';
  assert.deepEqual(await connect(), [undefined, undefined]);
  assert.deepEqual([backend.view().serverBuild, backend.view().serverMade], [undefined, undefined]);
  assert.ok(Date.now() - backend.view().made < 3_600_000 * 24 * 30, 'The app knows when it was made.');
});

test('a server that was replaced while connected tells its new version', async (t) => {
  let answer = { status: 200, body: { version: '0.00.14' } };
  let asked = 0;
  const askVersion = async () => ((asked += 1), answer);
  t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: 1_000_000 });
  const backend = new EngineBackend({ askVersion });
  t.after(() => backend.close());
  const now = state({ connection: { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true } });
  backend.host = { controller: { state: now, busy: false, execute: async () => ({ ok: true, message: '' }) }, setHandsOn() {} };
  const settle = async (times) => {
    for (let n = 0; n < 200 && asked < times; n++) await new Promise((done) => setTimeout(done, 10));
    await new Promise((done) => setTimeout(done, 50));
    assert.equal(asked, times);
    return backend.view().serverVersion;
  };
  backend.publish(now);
  assert.equal(await settle(1), '0.00.14');
  answer = { status: 503, body: { code: 'service_unavailable' } };
  t.mock.timers.tick(59_000);
  assert.equal(await settle(1), '0.00.14');
  t.mock.timers.tick(1_000);
  assert.equal(await settle(2), '0.00.14', 'It is only restarting.');
  answer = { status: 200, body: { version: '0.00.15' } };
  t.mock.timers.tick(60_000);
  assert.equal(await settle(3), '0.00.15');
});

test('a server that was away tells its new version as soon as it is back', async (t) => {
  let asked = 0;
  let version = '0.00.31';
  let health = { status: 200, body: { parts: [], problems: [] } };
  t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: 1_000_000 });
  const backend = new EngineBackend({
    askVersion: async () => ((asked += 1), { status: 200, body: { version } }),
    askLibrary: async ({ path }) => (path === '/health' ? health : { status: 404 }),
  });
  t.after(() => backend.close());
  // It rests, so the connection of the engine never says that the server was away.
  const now = state({ connection: { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true } });
  backend.host = { controller: { state: now, enrolled: true, busy: false, execute: async () => ({ ok: true, message: '' }) }, setHandsOn() {} };
  const after = async (seconds) => {
    t.mock.timers.tick(seconds * 1000);
    for (let n = 0; n < 20; n++) await new Promise((done) => setImmediate(done));
  };
  backend.publish(now);
  await after(1);
  assert.equal(backend.view().serverVersion, '0.00.31');
  // The next question for the version comes a minute after this one.
  await after(50);
  health = { status: 0, body: null };
  await after(11);
  assert.equal(backend.view().health.trouble, 'server_away');
  const before = asked;
  version = '0.00.40';
  health = { status: 200, body: { parts: [], problems: [] } };
  await after(15);
  await after(1);
  assert.equal(backend.view().health.trouble, undefined);
  assert.equal(asked, before + 1);
  assert.equal(backend.view().serverVersion, '0.00.40');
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

test('whoever asks for a new collection is not told how far the last one of that profile got', async (t) => {
  const run = (more) => ({ message: '', startedAt: '2027-01-01T00:00:00Z', progress, ...more });
  const now = state({ run: run({ phase: 'working', progress: { ...progress, posts_processed: 38 } }) });
  const backend = new EngineBackend();
  t.after(() => backend.close());
  backend.host = {
    // The host tells its news only a moment later.
    controller: { state: now, busy: false, execute: async () => ((now.run = run({ phase: 'starting', startedAt: '2027-01-01T01:00:00Z', progress: null })), { ok: true, message: '' }) },
    setHandsOn() {},
  };
  backend.publish(structuredClone(now));
  now.run = { ...now.run, phase: 'completed' };
  backend.publish(structuredClone(now));
  const seen = () => (({ state, postsDone, postsTotal }) => [state, postsDone, postsTotal])(backend.view().run);
  assert.deepEqual(seen(), ['done', 40, 40]);
  assert.equal((await backend.command({ type: 'collect' })).ok, true);
  assert.deepEqual(seen(), ['working', 0, undefined]);
});

test('the owner reads what became of the report', async () => {
  for (const made of [true, false]) {
    const backend = new EngineBackend({ report: async () => made });
    backend.publish(state());
    assert.equal((await backend.command({ type: 'report' })).ok, made);
    assert.match(backend.view().said, made ? /이 컴퓨터에만/ : /만들지 못했습니다/);
  }
});

test('that asking to be connected came to nothing is told until this computer asks again', async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-asked-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'own.json');
  const opened = () => new EngineBackend({ own: new Own(path) });
  const alone = (connection) => state({ connection: { message: '', server: '', bootstrapSelected: false, ...connection } });
  const problem = (backend, connection) => {
    backend.publish(alone(connection));
    return backend.view().engine.joining.problem;
  };
  assert.match(problem(opened(), { phase: 'error', refusal: 'connection_expired' }), /10분/);
  // The app was opened again, twice, before the owner looked.
  for (const phase of ['unknown', 'checking', 'error']) assert.match(problem(opened(), { phase }), /10분/);
  const backend = opened();
  assert.equal(problem(backend, { phase: 'enrolling' }), undefined);
  assert.equal(problem(opened(), { phase: 'unknown' }), undefined);
  assert.match(problem(backend, { phase: 'error', situation: 'connection_declined' }), /거절/);
  assert.equal(problem(backend, { phase: 'ready', bootstrapSelected: true }), undefined);
  assert.equal(problem(opened(), { phase: 'unknown' }), undefined);
});

test('an address that is too long is one that cannot be read', async () => {
  const backend = new EngineBackend();
  backend.publish(state());
  const command = parseCommand({ type: 'enroll', code: `http://${'a'.repeat(600)}`, computer: 'Mac' });
  assert.match((await backend.command(command)).message, /서버 주소를 읽지 못했습니다/);
});

test('who is behind is the same here as for the server, and is told before the work is refused', async (t) => {
  for (const [app, server, expected] of [
    [[1, 1], [1, 1], undefined],
    [[4, 1], [2, 1], undefined],
    [[2, 1], [4, 2], undefined],
    [[2, 1], [4, 3], 'update_required'],
    [[4, 3], [2, 1], 'server_too_old'],
  ]) {
    const [one, other] = [app, server].map(([number, accepts_from]) => ({ number, accepts_from }));
    assert.equal(apart(one, other), expected);
  }
  let answer = '{"version":"0.00.90","contract":{"number":9,"accepts_from":9}}';
  const askVersion = async () => ({ status: 200, body: JSON.parse(answer) });
  const connection = { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true };
  const connect = async (askLibrary) => {
    const backend = new EngineBackend({ askLibrary, askVersion });
    t.after(() => backend.close());
    backend.publish(state({ connection }));
    for (let n = 0; n < 200 && !backend.view().serverVersion; n++) await new Promise((done) => setTimeout(done, 10));
    return backend;
  };
  const words = (view) => collecting(view, Date.now()).notices.find(({ key }) => key === 'versions')?.title;
  const later = await connect(async () => ({ status: 0 }));
  assert.equal(later.view().mismatch, 'update_required');
  assert.equal(words(later.view()), '앱이 오래됐습니다');
  // From before the number was told.
  answer = '{"version":"0.00.12"}';
  assert.equal((await connect(async () => ({ status: 404 }))).view().mismatch, 'server_too_old');
  // One that works with this app and knows less.
  answer = '{"version":"0.00.65","contract":{"number":2,"accepts_from":1}}';
  const earlier = await connect(async () => ({ status: 404 }));
  assert.equal(earlier.view().mismatch, 'server_behind');
  assert.equal(words(earlier.view()), undefined);
  const refused = await earlier.command({ type: 'speed', speed: 'fast' });
  assert.match(refused.message, /이전 버전/);
  const same = await connect(async () => ({ status: 0 }));
  assert.equal(same.view().mismatch, undefined);
});

test('after a collection of all the owner reads which profiles it could not collect from, and why', () => {
  const view = viewFromState(state({
    mode: 'all',
    run: { phase: 'completed', startedAt: '2027-01-01T00:00:00Z', progress },
    activity: [{ id: 1, at: '2027-01-01T00:00:00Z', level: 'warning', message: '', news: 'private_passed', profile: 'demo_mina' }],
  }));
  assert.match(view.history[0].text, /^demo_mina: 비공개/);
  const lead = (missed) => collecting({ ...view, engine: { ...view.engine, missed } }, Date.now()).lead;
  assert.doesNotMatch(lead(undefined), /받지 못한/);
  assert.match(lead([{ name: 'demo_mina', situation: 'profile_private' }, { name: 'demo_sora', situation: 'profile_gone' }]), /2개 있습니다: demo_mina\(비공개\), demo_sora\(인스타그램에 없음\)\. 나머지는/);
  const many = Array.from({ length: 7 }, (_, i) => ({ name: `demo_${i}`, situation: 'profile_off' }));
  assert.match(lead(many), /7개 있습니다: demo_0.*demo_4\(꺼 둠\) 등\./);
});

test('chosen profiles are refused with a reason, and what goes on is left alone', async (t) => {
  const asked = [];
  const names = Array.from({ length: 11 }, (_, i) => `demo_${i}`);
  const now = state({ profiles: names.map((username) => ({ username })), run: { phase: 'working', message: '', startedAt: '2027-01-01T00:00:00Z', progress } });
  const backend = new EngineBackend();
  t.after(() => backend.close());
  backend.host = {
    controller: { state: now, busy: false, execute: async (request) => (asked.push(request.type), { ok: true, message: '' }) },
    setHandsOn() {},
  };
  const choose = async (command) => (await backend.command({ type: 'collect-chosen', ...command })).message;
  assert.match(await choose({ names, switch: true }), /10개까지 .*11개를/);
  assert.match(await choose({ names: names.slice(0, 2) }), /받는 중에는/);
  assert.deepEqual(asked, []);
  now.run = { ...now.run, phase: 'completed' };
  assert.match(await choose({ names: ['demo_0', 'demo_gone'] }), /켜 둔 프로필이 아닙니다: demo_gone/);
});

test('without any work a pause is about the turns of the sets, until something is collected again', async (t) => {
  let mine = [];
  const asked = [];
  const now = state({ run: { phase: 'completed', message: '', startedAt: '2027-01-01T00:00:00Z', progress } });
  const own = new Own();
  const askLibrary = async ({ path }) => (path === '/chosen' ? { status: 200, body: { most: 10, sets: 3, others: [], picked: [], mine, now: '2027-01-01T00:00:00Z' } } : { status: 0 });
  const paused = async () => {
    const backend = new EngineBackend({ own, askLibrary });
    t.after(() => backend.close());
    backend.host = { controller: { state: now, busy: false, enrolled: true, execute: async ({ type }) => (type !== 'preferences' && asked.push(type), { ok: true, message: '' }) }, setHandsOn() {} };
    backend.publish(now);
    await new Promise((done) => setTimeout(done, 10));
    return backend;
  };
  const without = await paused();
  assert.equal((await without.command({ type: 'pause' })).code, 'nothing_to_do');
  assert.equal(own.state.paused, undefined, 'What is refused leaves nothing behind.');
  mine = [{ set: 1, computer: 'x', name: 'Mac', removed: false, every: 'week', late: false, due: false, due_at: '2027-02-01T00:00:00Z', profiles: [{ id: 1, username: 'demo_haru', left: false }] }];
  const backend = await paused();
  assert.equal((await backend.command({ type: 'pause' })).ok, true);
  assert.deepEqual([own.state.paused, backend.view().schedule.paused], [true, true]);
  assert.equal((await backend.command({ type: 'resume' })).ok, true);
  assert.deepEqual([own.state.paused, backend.view().schedule.paused], [undefined, undefined]);
  assert.deepEqual(asked, [], 'Nothing is collected before a turn comes.');

  // Stopped work is paused already, so the answer is about the turns.
  now.recovery = { ...now.recovery, current: { state: 'paused' } };
  assert.equal((await backend.command({ type: 'pause' })).ok, true);
  assert.equal(own.state.paused, true);
  now.recovery = { ...now.recovery, current: null };
  assert.equal((await backend.command({ type: 'resume' })).ok, true);

  // Paused between two of several profiles, it goes on with the next.
  asked.length = 0;
  await backend.command({ type: 'pause' });
  own.change({ chosen: { names: ['demo_a', 'demo_haru'], left: ['demo_haru'] } });
  await backend.command({ type: 'resume' });
  assert.equal(own.state.paused, undefined);
  assert.ok(asked.length, 'The next profile has its turn.');
});

test('posts that a visit left for the next turn stand with the facts of its run', () => {
  const facts = (more) => viewFromState(state({ run: { phase: 'completed', startedAt: null, progress: { ...progress, ...more } } })).engine.facts;
  assert.equal(facts({ posts_left: 120 }).nextTurn, 120);
  for (const more of [{}, { posts_left: 0 }]) assert.equal(Object.hasOwn(facts(more), 'nextTurn'), false);
});

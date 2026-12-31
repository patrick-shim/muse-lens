// What the tests expect to read is in the time of Korea.
process.env.TZ = 'Asia/Seoul';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { hostCommands, problemWords, viewFromState } from '../out/test/engine-view.mjs';
import { PhotoFeed } from '../out/test/photos.mjs';
import { Collections, freshCollection } from '../out/test/collections.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Judged } from '../out/test/judged.mjs';
import { Library } from '../out/test/library.mjs';
import { awayOf, Outage } from '../out/test/outage.mjs';
import { AppSettings } from '../out/test/app-settings.mjs';
import { collecting } from '../out/test/collecting.mjs';
import { causes } from '../out/test/alarms.mjs';
import { hasRoom } from '../out/test/room.mjs';
import { withoutNetwork } from '../out/test/no-network.mjs';
import { Own } from '../out/test/own.mjs';
import { Pictures } from '../out/test/pictures.mjs';
import { SIGN_IN } from '../out/test/host/instagram/instagram.mjs';
import { SignIn } from '../out/test/sign-in.mjs';
import { developingNote, hoursNote, writtenTime, mainAction, speedNote, workChoice } from '../out/test/presentation.mjs';
import { parseCommand } from '../out/test/commands.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = (name, id, disposition = 'resumable') => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition });

test('stop puts the work aside, and it goes on later', async () => {
  const sent = [];
  let now = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery: { current: work('demo_haru', '1'), saved: [], canSave: false } });
  const backend = new EngineBackend({ own: new Own() });
  const controller = {
    busy: false,
    get state() { return now; },
    async execute(request) {
      sent.push(request.type);
      if (request.type === 'stop') now = state({ run: { phase: 'paused', message: 'Stopped by the operator.', progress }, recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
      if (request.type === 'save-current') now = state({ recovery: { current: null, saved: [work('demo_haru', '1')], canSave: false } });
      backend.publish(now);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(now);
  backend.command({ type: 'stop' });
  while (sent.length < 2) await new Promise((done) => setTimeout(done, 5));
  assert.deepEqual(sent, ['stop', 'save-current']);
  const view = backend.view();
  assert.deepEqual([view.run.state, view.engine.unfinished, view.said], ['idle', { canResume: true, canRetry: false, aside: true }, undefined]);
  const [restore, then] = hostCommands(now, { type: 'resume' });
  assert.deepEqual(restore, { type: 'restore', campaignId: '1' });
  const taken = (disposition) => then(state({ recovery: { current: { ...work('demo_haru', '1'), disposition }, saved: [], canSave: true } })).type;
  assert.deepEqual(['resumable', 'retryable_failed'].map(taken), ['resume', 'retry']);
  backend.close();
});

/** The app goes on by itself after a start. */
function takesUp() {
  const settings = new AppSettings();
  settings.change('auto_resume', true);
  return settings;
}

/** A backend whose host answers with `on`, by the type of the request. */
function hosted(first, on = {}, own = new Own(), settings = new AppSettings(), more = {}) {
  const sent = [];
  const backend = new EngineBackend({ own, settings, ...more });
  const controller = {
    busy: false,
    state: first,
    async execute(request) {
      sent.push(request.type);
      const next = on[request.type]?.(this.state);
      if (next) this.state = next;
      backend.publish(this.state);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(first);
  return { backend, controller, sent };
}

/** What the host is asked to begin, and whether the owner's word is with it. */
function begun({ controller }) {
  const all = [];
  const { execute } = controller;
  controller.execute = function (request) {
    if (['start', 'resume', 'retry'].includes(request.type)) all.push([request.type, request.asked]);
    return execute.call(this, request);
  };
  return all;
}

test('only what the owner starts goes on after the app stopped for good, and no work that begins by itself', async () => {
  const recovery = (disposition) => ({ current: work('demo_haru', '1', disposition), saved: [], canSave: true });
  const refused = { phase: 'needs_attention', situation: 'gave_up', message: '', startedAt: new Date().toISOString() };
  for (const [disposition, type] of [['resumable', 'resume'], ['retryable_failed', 'retry']]) {
    const now = hosted(state({ run: refused, recovery: recovery(disposition) }));
    const all = begun(now);
    await now.backend.command({ type: 'resume' });
    assert.deepEqual(all, [[type, true]]);
    now.backend.close();
  }
  // The app was opened again, with work of before or between two profiles.
  const profiles = [{ username: 'demo_haru' }, { username: 'demo_bom' }];
  for (const [kept, more, type] of [[{ working: true }, { recovery: recovery('resumable') }, 'resume'], [{ chosen: { names: ['demo_haru', 'demo_bom'], left: ['demo_bom'] } }, { profiles, mode: 'one', selectedProfile: 'demo_bom' }, 'start']]) {
    const own = new Own();
    own.change(kept);
    const now = hosted(state({ connection: { phase: 'loading', message: '' } }), {}, own, takesUp());
    const all = begun(now);
    now.controller.state = state(more);
    now.backend.publish(now.controller.state);
    await new Promise((done) => setTimeout(done, 20));
    assert.deepEqual(all, [[type, undefined]]);
    now.backend.close();
  }
  // The day of a set of profiles came. The owner chose the same ones.
  const at = new Date().toISOString();
  const mine = [{ set: 1, computer: 'x', name: 'Mac', every: 'week', due_at: at, due: true, profiles: [{ id: 1, username: 'demo_haru', left: true }] }];
  const askLibrary = async ({ path }) => (path === '/chosen' ? { status: 200, body: { most: 5, sets: 3, now: at, mine, others: [], picked: [] } } : { status: 404 });
  const now = hosted(state({ profiles, mode: 'one', selectedProfile: 'demo_haru' }), {}, undefined, undefined, { askLibrary });
  const all = begun(now);
  for (let i = 0; i < 100 && !all.length; i++) await new Promise((done) => setTimeout(done, 50));
  await now.backend.command({ type: 'collect-chosen', names: ['demo_haru'] });
  assert.deepEqual(all, [['start', undefined], ['start', true]]);
  now.backend.close();
});

test('the day of a set of profiles does not try every hour what only the owner can start', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'], now: Date.parse('2026-12-29T00:00:00Z') });
  const due_at = new Date().toISOString();
  const mine = [{ set: 1, computer: 'x', name: 'Mac', every: 'week', due_at, due: true, profiles: [{ id: 1, username: 'demo_haru', left: true }] }];
  const askLibrary = async ({ path }) => (path === '/chosen' ? { status: 200, body: { most: 5, sets: 3, now: new Date().toISOString(), mine, others: [], picked: [] } } : { status: 404 });
  const profiles = [{ username: 'demo_haru' }];
  const now = hosted(state({ profiles, mode: 'one', selectedProfile: 'demo_haru' }), {
    start: () => state({ profiles, mode: 'one', selectedProfile: 'demo_haru', run: { phase: 'needs_attention', situation: 'gave_up', message: '', startedAt: new Date().toISOString() } }),
  }, undefined, undefined, { askLibrary });
  const all = begun(now);
  const pass = async (minutes) => {
    for (let i = 0; i < minutes; i++) {
      t.mock.timers.tick(60_000);
      for (let turn = 0; turn < 40; turn++) await Promise.resolve();
    }
  };
  await pass(10);
  assert.equal(all.length, 1);
  assert.equal(now.backend.view().run.situation, 'gave_up');
  await pass(20 * 60);
  assert.equal(all.length, 1);
  await pass(10 * 60);
  assert.equal(all.length, 2);
  now.backend.close();
});

test('a server that was away at the start is asked again, and the work goes on', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const connection = { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const own = new Own();
  own.change({ working: true });
  let there = false;
  const { backend, sent } = hosted(state({ connection }), {
    'check-connection': () => (there ? state({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } }) : undefined),
  }, own, takesUp());
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      await Promise.resolve();
    }
  };
  await pass(14);
  assert.deepEqual(sent, []);
  // An answer of the owner about something else does not end it.
  await backend.command({ type: 'dismiss' });
  await pass(300);
  const tries = sent.length;
  assert.ok(tries >= 3 && tries <= 5, `${tries}`);
  there = true;
  await pass(310);
  assert.deepEqual(sent.slice(tries), ['check-connection', 'resume']);
  await pass(600);
  assert.equal(sent.length, tries + 2);
  backend.close();
});

test('a computer that still waits to be accepted asks a server that comes back later', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const connection = { phase: 'error', server: '', bootstrapSelected: false, message: '' };
  for (const [asksOn, asks] of [[false, []], [true, ['check-connection']]]) {
    const { backend, sent } = hosted(state({ connection: { ...connection, asksOn } }), {});
    for (let i = 0; i < 40; i++) {
      t.mock.timers.tick(1_000);
      await Promise.resolve();
    }
    assert.deepEqual(sent, asks);
    backend.close();
  }
});

test('without any network the computer is to blame and not the server', () => {
  const away = { phase: 'error', situation: 'server_lost', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const lost = state({ connection: away, run: { phase: 'needs_attention', progress, situation: 'server_lost' }, recovery });
  let network = false;
  const { backend } = hosted(lost, {}, undefined, undefined, { network: () => network });
  const told = () => {
    const { run, engine } = backend.view();
    return [run.situation, engine.trouble];
  };
  assert.deepEqual(told(), ['network', 'network']);
  network = true;
  assert.deepEqual(told(), ['server_lost', 'server_lost']);
  const health = { trouble: 'server_away', parts: [{ part: 'server', tone: 'bad', text: '' }], problems: [] };
  const view = withoutNetwork({ run: { state: 'idle' }, health });
  assert.deepEqual([view.health.trouble, view.health.parts[0].text], ['network', '인터넷 연결이 끊겼습니다']);
  assert.equal(health.trouble, 'server_away');
  backend.close();
});

test('a collection that lost the server waits and goes on by itself, and the owner can end that', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const away = { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const working = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
  const lost = (more) => state({ run: { phase: 'needs_attention', progress, situation: 'server_lost', startedAt: working.run.startedAt }, recovery, ...more });
  let there = false;
  const own = new Own();
  const { backend, controller, sent } = hosted(working, {
    'check-connection': () => (there ? lost() : undefined),
    resume: () => working,
  }, own);
  const loses = () => backend.publish((controller.state = lost({ connection: away })));
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    }
  };
  loses();
  const { run, engine } = backend.view();
  assert.deepEqual([run.state, run.situation, engine.problem, own.state.working], ['waiting', 'server_away', undefined, true]);
  await pass(20);
  assert.ok(!sent.includes('resume'));
  there = true;
  const told = [];
  backend.subscribe((view) => told.push(view.run.state));
  await pass(60);
  assert.deepEqual([sent.at(-1), backend.view().run.state], ['resume', 'working']);
  assert.ok(!told.includes('needs_you'), 'nobody is asked for anything meanwhile');

  there = false;
  loses();
  sent.length = 0;
  assert.deepEqual(await backend.command({ type: 'pause' }), { ok: true });
  there = true;
  await pass(60);
  assert.ok(!sent.includes('resume'));
  assert.equal(own.state.working, false);
  backend.close();
});

test('without a way to Instagram a collection waits for hours, and asks nothing of it', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const working = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
  const own = new Own();
  const { backend, controller, sent } = hosted(working, { resume: () => working }, own);
  let way = false;
  controller.online = async () => way;
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    }
  };
  backend.publish((controller.state = state({ run: { phase: 'needs_attention', progress, situation: 'network_away', startedAt: working.run.startedAt }, recovery })));
  await pass(2 * 3_600);
  const { run } = backend.view();
  assert.deepEqual([run.state, run.situation, sent.includes('resume'), own.state.working], ['waiting', 'network_away', false, true]);
  way = true;
  await pass(20);
  assert.deepEqual([sent.at(-1), backend.view().run.state], ['resume', 'working']);
  backend.close();
});

test('a full disk is told at once, and the work goes on when there is room', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const working = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
  let room = false;
  const { backend, controller, sent } = hosted(working, { resume: () => working }, undefined, undefined, { room: async () => room });
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    }
  };
  backend.publish((controller.state = state({ run: { phase: 'needs_attention', progress, situation: 'disk_full', startedAt: working.run.startedAt }, recovery })));
  await pass(3_600);
  const { run } = backend.view();
  assert.deepEqual([run.state, run.situation, sent.includes('resume')], ['waiting', 'disk_full', false]);
  assert.deepEqual(causes({ run }).map(({ key, after }) => [key, after]), [['run:disk_full', 0]]);
  room = true;
  await pass(20);
  assert.deepEqual([sent.at(-1), backend.view().run.state], ['resume', 'working']);
  assert.deepEqual([await hasRoom(tmpdir(), 1), await hasRoom(tmpdir(), Infinity), await hasRoom('/nowhere')], [true, false, true]);
  backend.close();
});

test('after a breakdown of the engine a collection goes on by itself, and one that repeats is told', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const working = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
  const own = new Own();
  const { backend, controller, sent } = hosted(working, { resume: () => working }, own);
  const breaks = () => backend.publish((controller.state = state({ run: { phase: 'needs_attention', progress, situation: 'engine_ended', startedAt: working.run.startedAt }, recovery })));
  for (let time = 1; time <= 3; time++) {
    breaks();
    const { run } = backend.view();
    assert.deepEqual([run.state, run.situation, own.state.working], ['waiting', 'engine_again', true]);
    for (let i = 0; i < 25; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    }
    assert.deepEqual([sent.filter((type) => type === 'resume').length, backend.view().run.state], [time, 'working']);
  }
  breaks();
  const { run } = backend.view();
  assert.deepEqual([run.state, run.situation, own.state.working], ['needs_you', 'engine_ended', true]);
  backend.close();
});

test('a server that stays strange without one more post is told in the end', () => {
  const outage = new Outage();
  let now = 0;
  let tries = 0;
  for (outage.begins('server_away', 3, now); outage.away; outage.begins('server_away', 3, now)) {
    while (!outage.due(now)) now += 1_000;
    outage.ends();
    tries++;
  }
  assert.deepEqual([tries, now > 20 * 60_000, now < 40 * 60_000], [11, true, true]);
  outage.forget();
  // Before its first news a new run counts no post, and that is no progress.
  for (const posts of [3, 0, 3, 0]) outage.begins('engine_again', posts, now);
  assert.equal(outage.away, undefined);
  outage.forget();
  for (tries = 0, outage.begins('engine_again', 3, now); outage.away; outage.begins('engine_again', 3, now)) tries++;
  assert.equal(tries, 3, 'an engine that breaks down at the same post is told soon');
  outage.forget();
  outage.begins('server_away', 3, now);
  assert.ok(outage.away, 'so does the owner');
  outage.begins('server_away', 4, now);
  assert.ok(outage.away, 'a finished post starts the count again');
  for (const situation of ['sign_in', 'check_screen', 'page_changed', 'too_many_requests', 'rate_limit_stopped', 'taken_over', 'paused']) assert.equal(awayOf({ phase: 'needs_attention', situation }), undefined);
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'server_lost' }), 'server_away');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'network_away' }), 'network_away');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'engine_ended' }), 'engine_again');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'page_ended' }), 'page_again');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'storage_lost' }), 'storage_away');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'disk_full' }), 'disk_full');
});

test('collecting asks a server that was away once more before it is refused', async () => {
  const away = { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  let there = false;
  const { backend, sent } = hosted(state({ connection: away }), { 'check-connection': () => (there ? state() : undefined) });
  const refused = await backend.command({ type: 'collect' });
  assert.deepEqual([refused.ok, refused.code], [false, 'refused']);
  assert.match(refused.message, /서버에 닿지 않아/);
  there = true;
  assert.deepEqual(await backend.command({ type: 'collect' }), { ok: true });
  assert.deepEqual(sent, ['check-connection', 'check-connection', 'start']);
  backend.close();
});

test('a new app begins with the settings of its server, says that they are late, and a stop ends the wait', async () => {
  const answer = { status: 200, body: { computer: 'one', settings: {}, refused: [] } };
  let there = false;
  const settings = new AppSettings(undefined, async () => (there ? answer : { status: 0 }));
  const { backend, sent } = hosted(state(), {}, new Own(), settings);
  const late = async () => { while (!/설정을 받고/.test(backend.view().said)) await new Promise((done) => setTimeout(done, 5)); };
  const first = backend.command({ type: 'collect' });
  await late();
  await backend.command({ type: 'stop' });
  assert.equal((await first).ok, false);
  assert.deepEqual([sent.includes('start'), backend.view().said], [false, undefined]);
  const second = backend.command({ type: 'collect' });
  await late();
  there = true;
  assert.deepEqual(await second, { ok: true });
  assert.deepEqual([sent.at(-1), backend.view().said], ['start', undefined]);
  backend.close();
});

test('a new app whose settings never come does not begin, and says why', async () => {
  const settings = new AppSettings(undefined, async () => ({ status: 0 }));
  settings.received = async () => false;
  const { backend, sent } = hosted(state(), {}, new Own(), settings);
  const refused = await backend.command({ type: 'collect' });
  assert.deepEqual([refused.code, sent], ['refused', []]);
  assert.match(refused.message, /설정을 아직 받지 못해/);
  backend.close();
});

test('choosing a profile asks a server that was away once more before it is refused', async () => {
  // Without the server the engine tells no profiles at all.
  const away = state({ connection: { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' }, profiles: [] });
  let there = false;
  const { backend, sent } = hosted(away, { 'check-connection': () => (there ? state() : undefined) });
  for (const choice of [{ type: 'select-profile', name: 'demo_haru' }, { type: 'all-profiles' }]) {
    const refused = await backend.command(choice);
    assert.deepEqual([refused.ok, refused.code], [false, 'refused']);
    assert.match(refused.message, /서버와 잠깐 끊겼습니다/);
  }
  assert.match(backend.view().said, /연결되면/);
  backend.publish(state());
  assert.equal(backend.view().said, undefined, 'it is connected');
  backend.publish(away);
  there = true;
  assert.deepEqual(await backend.command({ type: 'select-profile', name: 'demo_haru' }), { ok: true });
  assert.deepEqual(sent, ['check-connection', 'check-connection', 'check-connection', 'select-profile']);
  backend.close();
});

test('the speed can be chosen as soon as the server is back, also when it was never read', async () => {
  let there = false;
  let kept = 'normal';
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => {
      if (!there) return { status: 0 };
      if (path !== '/speed') return { status: 404 };
      if (method === 'PUT') kept = body.speed;
      return { status: 200, body: { speed: kept, offers: [{ speed: 'slow' }, { speed: 'normal' }], used: [] } };
    },
  });
  const away = state({ connection: { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' } });
  backend.host = { setHandsOn() {}, controller: { busy: false, state: away, async execute() { return { ok: true, message: '' }; } } };
  backend.publish(away);
  const refused = await backend.command({ type: 'speed', speed: 'slow' });
  assert.deepEqual([refused.code, refused.message], ['refused', '서버와 잠깐 끊겼습니다. 연결되면 다시 골라 주세요.']);
  there = true;
  assert.deepEqual([await backend.command({ type: 'speed', speed: 'slow' }), kept], [{ ok: true }, 'slow']);
  backend.close();
});

test('work whose stop takes long is put aside when it has ended', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: false };
  const { backend, controller, sent } = hosted(state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery }), {
    stop: () => state({ run: { phase: 'stopping', progress }, recovery }),
    'save-current': () => state({ recovery: { current: null, saved: [recovery.current], canSave: false } }),
  });
  controller.busy = true;
  const answer = backend.command({ type: 'stop' });
  for (let i = 0; i < 90; i++) {
    t.mock.timers.tick(1_000);
    for (let turn = 0; turn < 5; turn++) await Promise.resolve();
  }
  assert.deepEqual(await answer, { ok: true });
  assert.deepEqual(sent, ['stop']);
  controller.busy = false;
  controller.state = state({ run: { phase: 'paused', progress }, recovery: { ...recovery, canSave: true } });
  t.mock.timers.tick(1_000);
  assert.deepEqual(sent, ['stop', 'save-current']);
  assert.equal(backend.view().run.state, 'idle');
  backend.close();
});

test('with a full store of stopped work one more is not put aside, and the owner is told', async () => {
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: false };
  const { backend, sent } = hosted(state({ run: { phase: 'needs_attention', situation: 'taken_over', progress }, recovery }), {});
  const { code, message } = await backend.command({ type: 'stop' });
  assert.deepEqual([code, sent], ['refused', []]);
  assert.equal(message, problemWords('saved_full'));
  backend.close();
});

test('another choice of photos holds from the next work on, and the present one says so', async () => {
  const kept = { choice: 'any_trace', any_trace_from: 0.291, person_from: 0.4 };
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => (path === '/captions' ? { status: 404 } : { status: 200, body: { ...kept, ...(method === 'PUT' ? body : {}) } }),
  });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: false };
  const running = { run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery };
  let now = state(running);
  backend.host = { setHandsOn() {}, controller: { busy: true, get state() { return now; }, async execute() { return { ok: true, message: '' }; } } };
  backend.publish(now);
  await new Promise((done) => setTimeout(done, 5));
  assert.equal(backend.view().choice.work, undefined, 'nothing has told it yet');
  now = state({ ...running, processing: { confidence_threshold: null, uncertain_threshold: null } });
  backend.publish(now);
  assert.equal(backend.view().choice.work, undefined, 'the engine has not read the work yet');
  now = state({ ...running, processing: { confidence_threshold: 0.4, uncertain_threshold: 0.291 } });
  backend.publish(now);
  assert.deepEqual([backend.view().choice.work, backend.view().choice.note], ['any_trace', undefined]);
  assert.deepEqual(await backend.command({ type: 'photo-choice', choice: 'person' }), { ok: true });
  assert.match(backend.view().choice.note, /^다음 수집부터 적용됩니다\. 지금 받는/);
  now = state({ run: { phase: 'paused', progress }, recovery: { ...recovery, canSave: true } });
  backend.publish(now);
  assert.match(backend.view().choice.note, /이어서 받으면 시작할 때 고른/);
  assert.match(workChoice(backend.view()), /조금이라도 보이면 모두/);
  backend.close();
});

test('a faster choice looks again at a wait for a limit, and a slower one leaves it', async () => {
  const offers = [['slow', 140, 200], ['normal', 30, 300], ['fast', 20, 400]].map(([speed, minutes_for_100_posts, posts_a_day]) => ({ speed, minutes_for_100_posts, posts_a_day }));
  const posts_from = new Date(Date.now() + 20 * 36e5).toISOString();
  let speed = 'normal';
  let refusing = false;
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => {
      if (path !== '/speed') return { status: 404 };
      if (method === 'PUT' && refusing) return { status: 0 };
      if (method === 'PUT') ({ speed } = body);
      return { status: 200, body: { speed, offers, used: [], posts_from } };
    },
  });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const day = { phase: 'paused', progress, waitReason: 'pace_limit', retryAt: posts_from };
  let now = state({ run: day, recovery });
  const sent = [];
  backend.host = { setHandsOn() {}, controller: { busy: false, get state() { return now; }, async execute({ type }) {
    sent.push(type);
    now = type === 'stop' ? state({ run: { phase: 'paused', progress }, recovery }) : state({ run: day, recovery });
    return { ok: true, message: '' };
  } } };
  backend.publish(now);
  await new Promise((done) => setTimeout(done, 5));
  assert.equal(backend.view().run.situation, 'pace_day');
  assert.match(speedNote(backend.view().speed), /100개에 약 30분, 하루 최대 300개입니다\.$/);
  assert.deepEqual(await backend.command({ type: 'speed', speed: 'slow' }), { ok: true });
  assert.match(speedNote(backend.view().speed), /약 2시간 20분, 하루 최대 200개/);
  assert.deepEqual(sent, []);
  assert.deepEqual(await backend.command({ type: 'speed', speed: 'fast' }), { ok: true });
  assert.match(speedNote(backend.view().speed), /막을 가능성이 더 큽니다/);
  assert.deepEqual(sent, ['stop', 'resume']);
  // Another computer chose another one, which this one has not seen yet.
  speed = 'slow';
  assert.deepEqual(await backend.command({ type: 'speed', speed: 'fast' }), { ok: true });
  assert.equal(speed, 'fast');
  assert.deepEqual(sent, ['stop', 'resume']);
  refusing = true;
  assert.equal((await backend.command({ type: 'speed', speed: 'normal' })).ok, false);
  assert.equal(backend.view().speed.speed, 'fast');
  assert.equal(parseCommand({ type: 'speed', speed: 'none' }), undefined);
  backend.close();
});

test('a wait is looked at again when the server would let it go on sooner: after a refusal, and one from before the app was opened', async () => {
  const hour = (more) => new Date(Date.now() + more * 36e5).toISOString();
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const free = { on: true, windows: [], free_until: hour(9) };
  const cases = [
    // The hours were set aside. The wait after the refusal goes on, or is over.
    ['pace_slow_down', hour(8), hour(8), []],
    ['pace_slow_down', hour(8), undefined, ['stop', 'resume']],
    ['pace_slow_down', hour(8), hour(3), ['stop', 'resume']],
    // Changed while the app was closed, so nothing is new in the first answer.
    ['pace_limit', undefined, undefined, ['stop', 'resume']],
    ['pace_limit', hour(2), hour(2), ['stop', 'resume']],
    ['pace_limit', hour(8), hour(8), []],
    ['pace_slow_down', undefined, undefined, ['stop', 'resume']],
  ];
  for (const [waitReason, before, after, expected] of cases) {
    let [hours, posts_from] = [{ on: true, windows: [] }, before];
    const askLibrary = async ({ method, path }) => {
      if (path !== '/speed') return { status: 404 };
      if (method === 'PUT') [hours, posts_from] = [free, after];
      return { status: 200, body: { speed: 'normal', offers: [{ speed: 'normal' }], used: [], hours, posts_from } };
    };
    const run = { phase: 'paused', progress, waitReason, retryAt: hour(8) };
    const { backend, sent } = hosted(state({ run, recovery }), { stop: () => state({ run: { phase: 'paused', progress }, recovery }), resume: () => state({ run: { phase: 'working', progress }, recovery }) }, undefined, undefined, { askLibrary });
    await new Promise((done) => setTimeout(done, 5));
    if (waitReason === 'pace_slow_down' && before) {
      assert.deepEqual(sent, []);
      await backend.command({ type: 'free', until: 'once' });
    }
    assert.deepEqual(sent, expected, JSON.stringify([waitReason, before, after]));
    backend.close();
  }
});

test('the hours of rest say when it goes on, and collecting once ends the wait', async () => {
  const offers = [{ speed: 'normal', minutes_for_100_posts: 30, posts_a_day: 500 }];
  const windows = [{ from: 600, to: 780 }, { from: 1020, to: 1320 }];
  const opens_at = new Date(Date.now() + 5 * 36e5).toISOString();
  let hours = { on: true, windows, opens_at };
  const asked = [];
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => {
      if (path !== '/speed') return { status: 404 };
      if (method === 'PUT') {
        asked.push(body);
        if (body.hours?.windows.length === 1) return { status: 422 };
        hours = body.free ? { on: true, windows, free_until: opens_at } : { ...body.hours, opens_at };
      }
      return { status: 200, body: { speed: 'normal', offers, hours, used: [], posts_from: opens_at } };
    },
  });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const waiting = { phase: 'paused', progress, waitReason: 'pace_limit', retryAt: opens_at };
  let now = state({ run: waiting, recovery });
  const sent = [];
  backend.host = { setHandsOn() {}, controller: { busy: false, get state() { return now; }, async execute({ type }) {
    sent.push(type);
    now = state({ run: { phase: 'paused', progress }, recovery });
    return { ok: true, message: '' };
  } } };
  backend.publish(now);
  await new Promise((done) => setTimeout(done, 5));
  assert.deepEqual([backend.view().run.state, backend.view().run.situation], ['waiting', 'hours']);
  assert.equal(hoursNote(backend.view().speed.hours), '10:00~13:00, 17:00~22:00에만 받습니다 (한국 시간).');
  assert.equal((await backend.command({ type: 'hours', on: true, windows: windows.slice(1) })).ok, false);
  assert.deepEqual(await backend.command({ type: 'hours', on: true, windows }), { ok: true });
  assert.deepEqual(sent, []);
  assert.deepEqual(await backend.command({ type: 'free', until: 'once' }), { ok: true });
  assert.deepEqual([asked.at(-1), sent], [{ free: 'once' }, ['stop', 'resume']]);
  const until = writtenTime('2026-01-31T13:00');
  assert.equal(new Date(until).toISOString(), '2026-01-31T04:00:00.000Z');
  assert.match(hoursNote({ on: true, windows, free_until: '2026-01-31T04:00:00Z' }), /1월 31일 13:00까지는 쉬지 않습니다/);
  await backend.command({ type: 'day-limit', until });
  assert.deepEqual(asked.at(-1), { day: { until: '2026-01-31T04:00:00.000Z' } });
  await backend.command({ type: 'day-limit', until: 'end' });
  assert.deepEqual(asked.at(-1), { day: 'end' });
  assert.equal(parseCommand({ type: 'day-limit', until: 'once' }), undefined);
  assert.match(speedNote({ speed: 'normal', offers, hours: { on: true, windows, day_free_until: '2026-01-31T04:00:00Z' } }), /1월 31일 13:00까지는 하루 한도가 없고 그 뒤에는 하루 최대 500개입니다/);
  const developing = { until: '2026-01-31T04:00:00Z', posts_an_hour: 150 };
  assert.match(developingNote({ developing }, Date.parse('2026-01-31T03:59:59Z')), /1월 31일 13:00까지 켜져 있습니다.*한 시간에 최대 150개/);
  assert.equal(developingNote({ developing }, Date.parse(developing.until)), undefined);
  await backend.command({ type: 'free', until });
  assert.deepEqual(asked.at(-1), { free: { until: '2026-01-31T04:00:00.000Z' } });
  for (const wrong of [{ on: true, windows: [] }, { on: true, windows: [{ from: 1, to: 2, x: 3 }] }, { on: 1, windows }]) assert.equal(parseCommand({ type: 'hours', ...wrong }), undefined);
  assert.equal(parseCommand({ type: 'free', until: 'always' }), undefined);
  backend.close();
});

test('the photos judged last show what each choice saves', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'judged-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const judged = new Judged(folder);
  const scores = [...Array.from({ length: 10 }, () => 0.01), 0.3, 0.35, ...Array.from({ length: 90 }, () => 0.95)];
  scores.forEach((score, i) => judged.add(`p${i}`, Buffer.from('x'), score));
  judged.add('p101', Buffer.from('x'), 0.95);
  const { examples, judged: found } = new Judged(folder).view({ choice: 'person', any_trace_from: 0.291, person_from: 0.4 });
  assert.deepEqual(found, { all: 100, any_trace: 92, person: 90 });
  assert.deepEqual(examples.map((e) => e.strictest), [undefined, undefined, undefined, 'any_trace', 'any_trace', 'person', 'person', 'person', 'person']);
  assert.equal(String(judged.read(examples[0].src)), 'x');
  assert.equal(judged.read('app://muselens/judged/../x'), undefined);
});

test('a refused choice of photos says why', async () => {
  const answers = { GET: { status: 200, body: { choice: 'person', any_trace_from: 0.291, person_from: 0.4 } }, PUT: { status: 409, body: { code: 'conflict', message: 'The configuration changed meanwhile.' } } };
  const library = new Library(async ({ method, path }) => (path === '/captions' ? { status: 404 } : answers[method]), () => {});
  await library.begin();
  assert.deepEqual([library.choice.choice, library.counts], ['person', undefined]);
  assert.match(await library.choose('any_trace'), /다른 곳에서 설정을 함께 바꾸고 있습니다/);
  assert.equal(library.choosing, undefined);
  answers.PUT = { status: 409, body: { code: 'conflict', message: 'The settings of @demo_haru do not fit the configuration for new work.' } };
  assert.match(await library.choose('any_trace'), /@demo_haru/);
  answers.PUT = { status: 200, body: { ...answers.GET.body, choice: 'any_trace' } };
  assert.equal(await library.choose('any_trace'), undefined);
  assert.equal(library.choice.choice, 'any_trace');
  // Another line for the same choice.
  const asked = [];
  const ask = library.ask;
  library.ask = (request) => (asked.push(request.body), ask(request));
  answers.PUT = { status: 200, body: { ...answers.GET.body, choice: 'any_trace', any_trace_from: 0.2 } };
  assert.equal(await library.choose('any_trace', 0.2), undefined);
  assert.deepEqual([asked, library.choice.any_trace_from], [[{ choice: 'any_trace', any_trace_from: 0.2 }], 0.2]);
  answers.PUT = { status: 422, body: { code: 'invalid_request' } };
  assert.match(await library.choose('any_trace', 0.1), /받아들이지 않았습니다/);
});

test('a choice of photos made on another computer shows here, and one made here is sent in any case', async () => {
  const there = { choice: 'person', any_trace_from: 0.291, person_from: 0.4 };
  const sent = [];
  const library = new Library(async ({ method, path, body }) => {
    if (path !== '/photo-choice') return { status: 404 };
    if (method === 'PUT') sent.push(Object.assign(there, body).choice);
    return { status: 200, body: { ...there } };
  }, () => {});
  await library.begin();
  there.choice = 'any_trace';
  await library.look(false, Date.now() + 61_000);
  await new Promise(setImmediate);
  assert.equal(library.choice.choice, 'any_trace');
  // Changed again a moment ago, so what this app still shows is no reason to send nothing.
  there.choice = 'person';
  assert.equal(await library.choose('any_trace'), undefined);
  assert.deepEqual([sent, there.choice], [['any_trace'], 'any_trace']);
});

test('a server that tells it is there again is asked at once', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'], now: 1_000_000 });
  let there = false;
  const connection = { phase: 'error', situation: 'server_lost', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const askLibrary = async () => (there ? { status: 200, body: { parts: [], problems: [] } } : { status: 0 });
  const { backend, controller, sent } = hosted(state({ connection }), { 'check-connection': () => (there ? state() : undefined) }, new Own(), new AppSettings(), { askLibrary });
  controller.enrolled = '/x';
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    }
  };
  await pass(400);
  const tries = sent.length;
  there = true;
  // The next try by itself would come only after minutes.
  await pass(17);
  assert.deepEqual([sent.length, controller.state.connection.phase], [tries + 1, 'ready']);
  backend.close();
});

test('a login that Instagram no longer takes is not called one', () => {
  const { backend, controller } = hosted(state());
  backend.signedIn(true);
  assert.equal(backend.view().signedIn, true);
  controller.state = state({ run: { phase: 'needs_attention', situation: 'sign_in' } });
  backend.publish(controller.state);
  assert.equal(backend.view().signedIn, false);
  // The owner signs in, and the work has not gone on yet.
  backend.signedIn(true);
  backend.publish(controller.state);
  assert.equal(backend.view().signedIn, true);
  backend.close();
});

test('a profile that was added elsewhere can be chosen', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const listed = [{ id: 1, username: 'demo_haru', state: 'active' }];
  const ask = async () => ({ status: 200, body: { profiles: [...listed], next_cursor: null } });
  const { backend, sent } = hosted(state(), {}, new Own(), new AppSettings(), { ask });
  await backend.profiles({ method: 'GET', path: '' });
  t.mock.timers.tick(1_000);
  assert.deepEqual(sent, []);
  listed.push({ id: 2, username: 'demo_other', state: 'active' });
  backend.publish(state({ run: { phase: 'working', progress } }));
  // The end of a run reads the list again.
  backend.publish(state());
  await new Promise(setImmediate);
  t.mock.timers.tick(1_000);
  assert.deepEqual(sent, ['refresh-profiles']);
  backend.close();
});

test('a rest runs out by itself, and the next step is no rest', () => {
  const feed = new PhotoFeed();
  feed.pause({ reason: 'step', seconds: 5 }, 0);
  assert.deepEqual([feed.view(1000).pause, feed.view(1000).next, feed.view(6000).next], [undefined, 5000, undefined]);
  feed.pause({ reason: 'rest', seconds: 60 }, 0);
  assert.deepEqual(feed.view(1000).pause, { situation: 'rest', from: 0, until: 60_000 });
  assert.equal(feed.view(60_001).pause, undefined);
});

test('pictures are kept by profile, the oldest go, and only their own addresses are read', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'pictures-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const pictures = new Pictures(folder);
  assert.equal(pictures.faces().demo_haru, undefined);
  const kept = Array.from({ length: 62 }, (_, i) => pictures.keep('demo_haru', pictures.live(Buffer.from(`${i}`).toString('base64'))));
  assert.equal(readdirSync(join(folder, 'demo_haru')).length, 60);
  assert.equal(String(pictures.read(kept.at(-1))), '61');
  assert.equal(pictures.latest('demo_haru')[0], kept.at(-1));
  // It stands for the profile as long as its file is there.
  const face = pictures.faces().demo_haru;
  assert.ok(pictures.read(face));
  pictures.keep('demo_haru', pictures.live('MQ=='));
  assert.ok(pictures.read(pictures.faces().demo_haru));
  // The name of a photo is forgotten with its picture, however long the app runs.
  const name = (i) => i.toString(16).padStart(64, '0');
  for (let i = 0; i < 70; i++) pictures.keep('demo_haru', pictures.live('MQ=='), name(i));
  assert.equal(pictures.named(name(0)), undefined);
  assert.ok(pictures.read(pictures.named(name(69))));
  for (const address of ['app://muselens/photo/kept/../x/1.jpg', 'app://muselens/photo/kept/demo_haru/../../x', 'file:///etc/passwd'])
    assert.equal(pictures.read(address), undefined);
});

test('the sign-in opens by itself once, and the work goes on after it', () => {
  const guide = new SignIn();
  const home = 'https://www.instagram.com/';
  assert.equal(guide.next(undefined, ''), undefined);
  assert.equal(guide.next('sign_in', ''), 'open');
  assert.equal(guide.next('sign_in', ''), undefined);
  assert.equal(guide.next('sign_in', SIGN_IN), undefined);
  assert.equal(guide.next('sign_in', 'https://www.instagram.com/challenge/1/'), undefined);
  assert.equal(guide.next('sign_in', home), 'go-on');
  // The same question right after it is not answered again and again.
  const work = (from, to) => [from, to].forEach((now) => guide.works(now));
  for (const from of [0, 5 * 60_000]) {
    work(from, from + 4 * 60_000);
    assert.equal(guide.next('sign_in', home), 'open');
    assert.equal(guide.next('sign_in', SIGN_IN), undefined);
    assert.equal(guide.next('sign_in', home), undefined);
  }
  // It worked for a while, so this question is a new one.
  work(20 * 60_000, 40 * 60_000);
  guide.next('sign_in', SIGN_IN);
  assert.equal(guide.next('sign_in', home), 'go-on');
});

test('the work goes on by itself after a check, whatever its page is called', () => {
  const home = 'https://www.instagram.com/';
  for (const page of ['challenge/1/', 'auth_platform/codeentry/', 'some/new/step/', 'accounts/suspended/']) {
    for (const after of ['', 'some.one/', 'p/Ab_-1/', 'some.one/p/Ab_-1/']) {
      const guide = new SignIn();
      // Another page would take the check away from the owner.
      assert.equal(guide.next('check', home + page), undefined);
      assert.equal(guide.next('check', `${home}another/step/`), undefined);
      assert.equal(guide.next('check', home + after), 'go-on', `${page} ${after}`);
      assert.equal(guide.next('check', home + after), undefined);
      // It asks again at once: Instagram is not asked over and over.
      guide.works(0);
      guide.works(60_000);
      assert.equal(guide.next('check', home + page), undefined);
      assert.equal(guide.next('check', home + after), undefined);
    }
  }
  // A question above a page that has posts cannot be seen from the address.
  const guide = new SignIn();
  assert.equal(guide.next('check', home), undefined);
  assert.equal(guide.next('check', home), undefined);
});

test('what was done is told in plain words, and nothing sounds like a limit that is none', () => {
  const told = (entry) => viewFromState(state({ activity: [{ id: 1, at: '2027-01-01T00:00:00Z', level: 'info', message: 'Slide 1', ...entry }] })).history.map(({ tone, text }) => `${tone} ${text}`);
  assert.deepEqual(told({ news: 'list_read', count: 1204 }), ['ok 포스트 목록을 읽었습니다. 1,204개를 확인합니다']);
  assert.deepEqual(told({ news: 'photo_sent', count: 2 }), ['ok 2번째 사진을 NAS로 보냈습니다']);
  assert.deepEqual(told({ level: 'warning' }), [], 'only for the log');
  assert.match(told({ situation: 'too_many_requests' })[0], /^warn .*막았습니다/);
});

test('the caption program is called again until the computers are back, and photos go on', (t) => {
  let now = Date.now();
  t.mock.method(Date, 'now', () => now);
  t.mock.timers.enable({ apis: ['setInterval'] });
  const running = state({ run: { phase: 'working', progress, startedAt: new Date(now).toISOString() } });
  const backend = new EngineBackend({ own: new Own() });
  const sent = [];
  let woken = 0;
  let looks = 0;
  let report = { at: now, written: 0, away: true, done: [] };
  backend.host = {
    setHandsOn() {},
    controller: { busy: true, state: running, captions: { refresh: () => { looks += 1; } }, execute: async (request) => { sent.push(request.type); return { ok: true, message: '' }; } },
    captions: { report: () => report, wake: () => { woken += 1; } },
  };
  backend.publish(running);
  const photo = (slide) => backend.live.photo({ post: 'P', slide, step: 'sent', picture: null, person: 1, outline: null, posted: null, sha256: String(slide).repeat(64) });
  const pass = (seconds) => { for (let n = 0; n < seconds; n += 1) { now += 1000; t.mock.timers.tick(1000); } };
  photo(1);
  pass(1200);
  // Long after the quick calls ended it still asks about once a minute.
  const before = [woken, looks];
  pass(600);
  assert.ok(woken - before[0] >= 9 && woken - before[0] <= 11, String(woken - before[0]));
  assert.ok(looks - before[1] >= 9, String(looks - before[1]));
  photo(2);
  assert.equal(backend.view().run.state, 'working');
  assert.equal(backend.view().engine.problem, undefined);
  assert.deepEqual(sent, [], 'nothing was stopped');
  // Back again, a caption that a killed program left behind does not hold anything up.
  report = { ...report, away: false, now: { sha256: '1'.repeat(64), slot: 0, since: now - 400_000, text: '' } };
  const back = woken;
  pass(600);
  assert.ok(woken > back);
  backend.close();
});

test('right after a stop it is a pause, before the work is read again', () => {
  const view = viewFromState(state({ connection: { phase: 'checking', bootstrapSelected: true, message: '' }, run: { phase: 'paused', message: 'Work stopped', progress } }));
  assert.equal(view.run.state, 'paused');
  assert.deepEqual([mainAction(view).label, mainAction(view).off], ['계속', true]);
});

test('more posts are only expected while the list is read', () => {
  const more = (phase) => viewFromState(state({ run: { phase: 'working', progress: { ...progress, phase } } })).engine.facts.more;
  assert.deepEqual([more('discovery'), more('posts')], [true, false]);
});

test('another profile can be chosen after a stop, and stopped work is found again', () => {
  const held = state({ recovery: { current: work('demo_haru', 1), saved: [], canSave: true } });
  const [first, pick] = hostCommands(held, { type: 'select-profile', name: 'demo_mina' });
  assert.deepEqual(first, { type: 'save-current' });
  assert.deepEqual(pick(state({ recovery: { current: null, saved: [work('demo_haru', 1)], canSave: false } })), { type: 'select-profile', username: 'demo_mina' });
  const back = state({ selectedProfile: 'demo_mina', recovery: { current: null, saved: [work('demo_haru', 1)], canSave: false } });
  assert.deepEqual(hostCommands(back, { type: 'select-profile', name: 'demo_haru' })[0], { type: 'restore', campaignId: 1 });
  assert.deepEqual(viewFromState(back).engine.choices.map((c) => !!c.stopped), [false, true, false]);
  // Work that the server ended is not offered.
  const ended = state({ recovery: { current: null, saved: [work('demo_haru', 1, 'cancelled')], canSave: false } });
  assert.ok(viewFromState(ended).engine.choices.every((c) => !c.stopped));
});

test('a profile that was added a moment ago can be chosen at once', async () => {
  const backend = new EngineBackend({ own: new Own(), ask: async () => ({ status: 200, body: { profiles: [] } }) });
  const sent = [];
  const controller = {
    busy: false,
    state: state(),
    async execute(request) {
      sent.push(request.type);
      const known = this.state.profiles.some(({ username }) => username === request.username);
      if (request.type === 'refresh-profiles') this.state = state({ profiles: [...this.state.profiles, { username: 'demo_new', folder: '새' }] });
      if (request.type === 'select-profile' && known) this.state = { ...this.state, selectedProfile: request.username };
      return { ok: request.type !== 'select-profile' || known, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(controller.state);
  await backend.profiles({ method: 'POST', path: '', body: {} });
  assert.deepEqual(await backend.command({ type: 'select-profile', name: 'demo_new' }), { ok: true });
  assert.deepEqual([sent, controller.state.selectedProfile], [['refresh-profiles', 'select-profile'], 'demo_new']);
  backend.close();
});

test('a choice that did not take hold is no success, and nothing begins', async () => {
  const { backend, sent } = hosted(state({ mode: 'one', selectedProfile: 'demo_haru' }));
  const answer = await backend.command({ type: 'switch-profile', name: 'demo_mina' });
  assert.equal(answer.ok, false);
  assert.match(answer.message, /다시 골라/);
  assert.deepEqual(sent, ['select-profile']);
  backend.close();
});

test('the same change of profile asked for many times at once begins once, and one after it begins that profile', async () => {
  const on = {
    'save-current': (now) => state({ ...now, recovery: { current: null, saved: [work('demo_haru', 7)], canSave: false } }),
    'select-profile': (now) => state({ ...now, mode: 'one', selectedProfile: 'demo_mina' }),
    start: (now) => state({ ...now, run: { phase: 'working', startedAt: new Date().toISOString() } }),
  };
  const held = () => state({ run: { phase: 'paused', progress }, recovery: { current: work('demo_haru', 7), saved: [], canSave: true } });
  const wanted = { type: 'switch-profile', name: 'demo_mina' };
  for (const next of [Array(4).fill(wanted), [{ type: 'collect' }]]) {
    const { backend, sent } = hosted(held(), on);
    const answers = await Promise.all([wanted, ...next].map((command) => backend.command(command)));
    assert.equal(answers.filter(({ ok }) => ok).length, 1);
    assert.deepEqual(sent, ['save-current', 'select-profile', 'start']);
    assert.equal(backend.view().run.profile, 'demo_mina');
    backend.close();
  }
});

test('work that the server ended does not keep its profile from being chosen anew', () => {
  const held = state({ recovery: { current: work('demo_haru', 1, 'cancelled'), saved: [], canSave: true } });
  const [aside, pick] = hostCommands(held, { type: 'select-profile', name: 'demo_haru' });
  assert.deepEqual(aside, { type: 'save-current' });
  const saved = [work('demo_haru', 1, 'cancelled')];
  assert.deepEqual(pick(state({ recovery: { current: null, saved, canSave: false } })), { type: 'select-profile', username: 'demo_haru' });
});

test('a profile whose stopped work is only being read counts as chosen', async () => {
  const { backend, controller, sent } = hosted(state());
  controller.busy = true;
  setTimeout(() => {
    controller.state = state({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
    controller.busy = false;
  }, 60);
  assert.deepEqual(await backend.command({ type: 'select-profile', name: 'demo_haru' }), { ok: true });
  assert.deepEqual(sent, []);
  backend.close();
});

test('what goes on already is asked for again without a refusal', async () => {
  const { backend, sent } = hosted(state({ mode: 'one', selectedProfile: 'demo_haru', run: { phase: 'working', progress } }));
  assert.deepEqual(await backend.command({ type: 'select-profile', name: 'demo_haru' }), { ok: true });
  assert.deepEqual(await backend.command({ type: 'collect' }), { ok: true });
  assert.deepEqual(await backend.command({ type: 'resume' }), { ok: true });
  assert.equal((await backend.command({ type: 'select-profile', name: 'demo_other' })).ok, false);
  assert.deepEqual(sent, []);
  backend.close();
});

test('the connection can be checked while the end of a run is still read', async () => {
  const { backend, controller, sent } = hosted(state({ run: { phase: 'completed', progress } }));
  const execute = controller.execute.bind(controller);
  controller.execute = async (request) => (controller.busy ? { ok: false, message: '' } : execute(request));
  controller.busy = true;
  setTimeout(() => { controller.busy = false; }, 60);
  assert.deepEqual(await backend.command({ type: 'check-connection' }), { ok: true });
  assert.deepEqual(sent, ['check-connection']);
  backend.close();
});

test('the moment the server needs to prepare the work is no wait', () => {
  const at = (ms, claimWait) => viewFromState(state({ run: { phase: 'working', startedAt: new Date(Date.now() - ms).toISOString(), claimWait } })).run.state;
  assert.deepEqual([at(1000, 'claim_processing'), at(20_000, 'claim_processing'), at(1000, 'server_unreachable')], ['working', 'waiting', 'waiting']);
});

/** A host that does what it is told, one step at a time. */
const simulated = (backend, begin) => {
  const sent = [];
  const controller = {
    busy: false,
    state: begin,
    set(more) {
      this.state = state({ ...this.state, ...more, run: { ...this.state.run, ...more.run } });
      backend.publish(this.state);
    },
    async execute(request) {
      sent.push(request.type === 'set-mode' ? `mode ${request.mode}` : request.type);
      if (request.type === 'set-mode') this.set({ mode: request.mode });
      if (request.type === 'preferences') this.set({ preferences: request.changes });
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(begin);
  return { controller, sent };
};
const soon = () => new Promise((done) => setTimeout(done, 80));

test('the detailed records are on before the next work begins, also after a rest', async () => {
  const backend = new EngineBackend({ own: new Own() });
  const { controller, sent } = simulated(backend, state());
  controller.busy = true;
  await backend.command({ type: 'detailed-tracing', on: true });
  assert.deepEqual(sent, []);
  controller.busy = false;
  await backend.command({ type: 'collect' });
  assert.deepEqual([sent, controller.state.preferences.extensiveTracing], [['preferences', 'start'], true]);
  controller.set({ run: { phase: 'working', startedAt: '2026-01-01T00:00:00Z', progress } });
  await backend.command({ type: 'detailed-tracing', on: false });
  assert.equal(sent.length, 2);
  controller.set({ run: { phase: 'paused', retryAt: new Date(Date.now() + 60_000).toISOString() } });
  await new Promise((done) => setTimeout(done, 1_100));
  assert.deepEqual([sent.slice(2), controller.state.preferences.extensiveTracing], [['preferences'], false]);
  backend.close();
});

test('work that the owner paused does not go on by itself after a restart', async () => {
  const own = new Own();
  const settings = takesUp();
  const backend = new EngineBackend({ own, settings });
  const { controller } = simulated(backend, state());
  controller.set({ run: { phase: 'working', startedAt: '2026-01-01T00:00:00Z', progress } });
  assert.equal(own.state.working, true);
  backend.command({ type: 'pause' });
  controller.set({ run: { phase: 'working' } });
  controller.set({ run: { phase: 'stopping' } });
  controller.set({ run: { phase: 'paused' }, recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
  assert.equal(own.state.working, false);
  backend.close();
  const again = new EngineBackend({ own, settings });
  const { sent } = simulated(again, state({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } }));
  await soon();
  assert.deepEqual(sent, []);
  again.close();
});

test('work that was going on when the app closed goes on, unless the owner did something first', async () => {
  for (const first of [false, true]) {
    const own = new Own();
    own.change({ working: true });
    const backend = new EngineBackend({ own, settings: takesUp() });
    const { controller, sent } = simulated(backend, state());
    backend.command({ type: first ? 'pause' : 'dismiss' });
    controller.set({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
    await soon();
    assert.deepEqual(sent, first ? [] : ['resume']);
    backend.close();
  }
});

test('work goes on after a breakdown of the app, and after a proper end unless the owner chose otherwise', async (t) => {
  const at = mkdtempSync(join(tmpdir(), 'muselens-own-'));
  t.after(() => rmSync(at, { recursive: true }));
  for (const [ends, working, wanted, goesOn] of [['breaks down', true, false, true], ['breaks down', false, true, false], ['is closed', true, false, false], ['is closed', true, true, true]]) {
    const file = join(at, `${ends} ${working} ${wanted}.json`);
    const last = new Own(file);
    last.opened();
    last.change({ working });
    if (ends === 'is closed') last.closed();
    const own = new Own(file);
    const settings = new AppSettings();
    settings.change('auto_resume', wanted);
    const backend = new EngineBackend({ own, settings });
    const { controller, sent } = simulated(backend, state());
    controller.set({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
    await soon();
    assert.deepEqual(sent, goesOn ? ['resume'] : [], `${ends}, working: ${working}, wanted: ${wanted}`);
    backend.close();
  }
});

test('a new collection keeps its numbers when its name comes after the pause', () => {
  const collections = new Collections();
  const backend = new EngineBackend({ own: new Own(), collections });
  const { controller } = simulated(backend, state());
  controller.set({ run: { phase: 'working', startedAt: '2026-01-01T00:00:00Z', progress } });
  for (const step of ['downloading', 'person', 'comparing', 'sending', 'sent']) backend.live.photo({ post: 'p', slide: 1, step, person: null, posted: null });
  controller.set({ run: { phase: 'stopping' } });
  controller.set({ run: { phase: 'paused' } });
  controller.set({ recovery: { current: work('demo_haru', '7'), saved: [], canSave: true } });
  assert.equal(backend.view().engine.photos.counts.saved, 1);
  assert.equal(collections.of('7').counts.saved, 1);
  // Other work that takes its place has its own.
  controller.set({ recovery: { current: work('demo_mina', '8'), saved: [], canSave: true } });
  assert.equal(backend.view().engine.photos.counts.saved, 0);
  backend.close();
});

test('the menu collects every profile, once that is chosen', async () => {
  const backend = new EngineBackend({ own: new Own() });
  const { sent } = simulated(backend, state());
  await backend.collectAll();
  assert.deepEqual(sent, ['mode all', 'start']);
  assert.ok(!backend.view().engine.switching);
  backend.close();
});

test('work that goes on shows how far it was while its list is read again, also after a restart', () => {
  const recovery = { current: work('demo_haru', 7), saved: [], canSave: true };
  const running = (more, startedAt) => state({ run: { phase: 'working', progress: { ...progress, ...more }, startedAt }, recovery });
  const collections = new Collections();
  const opened = (now) => {
    const backend = new EngineBackend({ own: new Own(), collections });
    backend.host = { setHandsOn() {}, controller: { state: now } };
    backend.publish(now);
    return backend;
  };
  const first = opened(running({ scope_total: 212, discovered: 212, history_terminal: 20, posts_processed: 131 }, '2027-01-01T00:00:00Z'));
  assert.deepEqual([first.view().run.postsDone, first.view().run.postsTotal], [151, 212]);
  for (const slide of [1, 2]) first.live.photo({ post: 'p', slide, step: 'sent', person: null, posted: null });
  first.close();

  // Put aside for another profile, its place in the list tells the same.
  const aside = opened(state({ selectedProfile: 'demo_mina', recovery: { current: null, saved: [work('demo_haru', 7)], canSave: false } }));
  assert.deepEqual(aside.view().engine.choices.filter((c) => c.reached).map((c) => [c.name, c.reached]), [['demo_haru', { done: 151, total: 212 }]]);
  aside.close();

  const again = opened(state({ recovery }));
  assert.deepEqual([again.view().run.state, again.view().run.postsDone, again.view().run.postsTotal], ['paused', 151, 212]);
  // The engine counts the photos of each run from nothing.
  again.publish(running({ scope_total: 212, saved: 0 }, '2027-01-02T00:00:00Z'));
  assert.equal(again.view().saved, 2);
  const reads = { phase: 'discovery', scope_total: 12, discovered: 12, history_terminal: 12, posts_processed: 0 };
  const seen = (more) => {
    again.publish(running(more, '2027-01-01T01:00:00Z'));
    const { run, engine } = again.view();
    return [run.postsDone, run.postsTotal, run.found, engine.facts.left];
  };
  assert.deepEqual(seen({ ...reads, scope_total: null }), [151, 212, 212, undefined]);
  assert.deepEqual(seen(reads), [151, 212, 212, 61]);
  // The finished posts are passed once more from the first one, and only then the count goes on.
  const posts = { phase: 'posts', scope_total: 214, discovered: 214, history_terminal: 20 };
  assert.deepEqual(seen({ ...posts, posts_processed: 0 }), [151, 214, 214, 63]);
  assert.deepEqual(seen({ ...posts, posts_processed: 131 }), [151, 214, 214, 63]);
  assert.deepEqual(seen({ ...posts, posts_processed: 133 }), [153, 214, 214, 61]);
  // Another profile of the same work begins at its own numbers.
  assert.deepEqual(seen({ ...reads, profile: 'demo_mina' }).slice(0, 2), [12, 12]);
  again.close();
});

test('the finished photos are the ones with a caption, after the few that come next', () => {
  const kept = freshCollection();
  const feed = new PhotoFeed();
  feed.begin(kept);
  const picture = (sha256) => `kept/${sha256}`;
  const told = () => feed.view(100, picture, () => ({ name: 'demo' })).photos.finished.map(({ id, state, text }) => `${id} ${state}${text ? ` ${text}` : ''}`);
  for (let n = 1; n <= 16; n++) feed.photo({ id: `p${n}`, slide: 1, step: 'sent', sha256: `s${n}`, posted: 5 }, n);
  // Without anything that writes captions they are all through.
  assert.deepEqual(told().slice(0, 2), ['p16 done', 'p15 done']);
  const done = Array.from({ length: 12 }, (_, i) => ({ sha256: `s${12 - i}`, slot: 0, at: 50 - i, ms: 2800, reason: '', text: `t${12 - i}` }));
  feed.captions({ at: 60, written: 12, away: false, done, now: { sha256: 's13', slot: 0, since: 60, text: 'be' } }, 61);
  assert.deepEqual(told(), ['p16 waiting', 'p15 waiting', 'p13 writing be', ...[12, 11, 10, 9, 8, 7, 6].map((n) => `p${n} done t${n}`)]);
  // They are there again after a restart.
  const again = new PhotoFeed();
  again.begin(structuredClone(kept));
  again.captions({ at: 70, written: 12, away: false, done: [] }, 71);
  assert.deepEqual(again.view(100, picture, () => ({ name: 'demo' })).photos.finished[2], { id: 'p12', src: 'kept/s12', slide: 1, state: 'done', savedAt: 12, posted: 5, text: 't12', computer: 'demo', seconds: 2.8 });
});

test('another profile is taken up during the work, and during a rest', async () => {
  const recovery = { current: work('demo_haru', 7), saved: [], canSave: true };
  const running = state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
  const { backend, sent } = hosted(running, {
    stop: () => state({ run: { phase: 'paused', progress }, recovery }),
    'save-current': (now) => state({ ...now, run: { phase: 'idle' }, recovery: { current: null, saved: [work('demo_haru', 7)], canSave: false } }),
    'select-profile': (now) => state({ ...now, selectedProfile: 'demo_mina' }),
    start: (now) => state({ ...now, run: { phase: 'working', startedAt: new Date().toISOString() } }),
  });
  assert.equal((await backend.command({ type: 'switch-profile', name: 'demo_haru' })).ok, false, 'it is at work on that one');
  assert.deepEqual(sent, []);
  assert.deepEqual(await backend.command({ type: 'switch-profile', name: 'demo_mina' }), { ok: true });
  assert.deepEqual(sent, ['stop', 'save-current', 'select-profile', 'start']);
  assert.deepEqual([backend.view().run.state, backend.view().run.profile], ['working', 'demo_mina']);
  backend.close();

  // The server lets nothing of the account begin before its rest is over, so the other one waits there.
  const rests = hosted(state({ run: { phase: 'paused', progress, retryAt: new Date(Date.now() + 9e5).toISOString() }, recovery }), {
    stop: () => state({ run: { phase: 'paused', progress }, recovery }),
    'save-current': (now) => state({ ...now, run: { phase: 'idle' }, recovery: { current: null, saved: [work('demo_haru', 7)], canSave: false } }),
    'select-profile': (now) => state({ ...now, selectedProfile: 'demo_mina' }),
    start: (now) => state({ ...now, run: { phase: 'working', startedAt: new Date().toISOString() } }),
  });
  assert.equal((await rests.backend.command({ type: 'switch-profile', name: 'demo_haru' })).ok, false, 'its own rest is not cut short');
  assert.deepEqual(rests.sent, []);
  assert.deepEqual(await rests.backend.command({ type: 'switch-profile', name: 'demo_mina' }), { ok: true });
  assert.deepEqual(rests.sent, ['stop', 'save-current', 'select-profile', 'start']);
  rests.backend.close();
});

test('a pause during a rest tells that the account still rests', () => {
  const until = Date.now() + 9e5;
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: false };
  const { backend } = hosted(state({ run: { phase: 'paused', progress, retryAt: new Date(until).toISOString() }, recovery }));
  assert.equal(backend.view().run.restsUntil, undefined, 'it is told as the rest itself');
  backend.publish(state({ run: { phase: 'paused', progress }, recovery }));
  assert.deepEqual([backend.view().run.state, backend.view().run.restsUntil], ['paused', until]);
  assert.match(collecting(backend.view(), Date.now()).lead, /까지 쉰 뒤 멈춘 곳부터/);
  assert.doesNotMatch(collecting(backend.view(), until + 1).lead, /쉰 뒤/);
  // Work that has just begun does not know of the rest yet, and must not look as if it read the list.
  backend.publish(state({ run: { phase: 'working', progress: { ...progress, phase: 'discovery' } }, recovery }));
  assert.match(JSON.stringify(collecting(backend.view(), Date.now()).lead), /쉬는 시간이 얼마나 남았는지/);
  backend.publish(state({ run: { phase: 'working', progress: { ...progress, phase: 'download' } }, recovery }));
  assert.equal(backend.view().run.restsUntil, undefined);
  backend.publish(state({ run: { phase: 'paused', progress }, recovery }));
  assert.equal(backend.view().run.restsUntil, undefined, 'the work went on meanwhile');
  backend.close();
});

test('while the account rests after a refusal, no start is said to read the list', async () => {
  const until = Date.now() + 9e5;
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: false };
  const speed = { speed: 'normal', offers: [{ speed: 'normal' }], used: [], posts_from: new Date(until).toISOString() };
  const after = async (waitReason) => {
    const { backend } = hosted(state({ recovery }), {}, new Own(), new AppSettings(), { askLibrary: async ({ path }) => (path === '/speed' ? { status: 200, body: speed } : { status: 404 }) });
    // It is asked for once the server is there.
    await backend.command({ type: 'speed', speed: 'normal' });
    assert.ok(backend.view().speed);
    backend.publish(state({ run: { phase: 'paused', progress, retryAt: new Date(until).toISOString(), waitReason }, recovery }));
    backend.publish(state({ run: { phase: 'paused', progress }, recovery }));
    const paused = backend.view().run;
    backend.publish(state({ run: { phase: 'idle' }, recovery: { current: null, saved: [], canSave: false } }));
    const { begins } = backend.view().run;
    backend.close();
    return [paused.begins, begins];
  };
  assert.deepEqual(await after(undefined), [undefined, { postsFrom: until, listsFrom: until, rests: true }]);
  // At a limit another profile still has its list read.
  assert.deepEqual(await after('pace_limit'), [undefined, { postsFrom: until }]);
  // That one is no rest of the account.
  assert.deepEqual(await after('app_update'), [undefined, { postsFrom: until }]);
});

test('the numbers of the captions change with each caption, and the server counts again soon', async () => {
  let waiting = 4;
  let today = 0;
  let asked = 0;
  const library = new Library(async ({ path }) => {
    if (path !== '/captions') return { status: 404 };
    asked += 1;
    return { status: 200, body: { waiting, written_today: today } };
  }, () => {});
  const now = Date.now();
  const numbers = () => [library.counts.waiting, library.counts.written_today];
  // It wrote some before this start of the app.
  library.wrote(20);
  await library.look(false, now);
  assert.deepEqual(numbers(), [4, 0]);
  library.wrote(22);
  assert.deepEqual(numbers(), [2, 2]);
  // Not for each one, but as soon as it may.
  await library.look(false, now + 5_000);
  assert.equal(asked, 1);
  // Another computer wrote one as well.
  [waiting, today] = [1, 3];
  await library.look(false, now + 15_000);
  assert.deepEqual([asked, ...numbers()], [2, 1, 3]);
  await library.look(false, now + 31_000);
  assert.equal(asked, 2);
  // The program was set up anew.
  library.wrote(0);
  assert.deepEqual(numbers(), [1, 3]);
  library.wrote(1);
  assert.deepEqual(numbers(), [0, 4]);
});

test('what the caption program wrote before this start of the app is not taken from the photos that wait', async () => {
  const library = new Library(async ({ path }) => (path === '/captions' ? { status: 200, body: { waiting: 235, written_today: 66 } } : { status: 404 }), () => {});
  await library.look();
  // The program tells of all its captions only after the server counted.
  library.wrote(4_000);
  assert.deepEqual(library.counts, { waiting: 235, written_today: 66 });
  library.wrote(4_001);
  assert.deepEqual(library.counts, { waiting: 234, written_today: 67 });
});

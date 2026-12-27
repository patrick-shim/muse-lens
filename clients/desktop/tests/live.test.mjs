import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { PhotoFeed } from '../out/test/photos.mjs';
import { Collections } from '../out/test/collections.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Judged } from '../out/test/judged.mjs';
import { Library } from '../out/test/library.mjs';
import { awayOf, Outage } from '../out/test/outage.mjs';
import { Own } from '../out/test/own.mjs';
import { Pictures } from '../out/test/pictures.mjs';
import { SignIn, SIGN_IN } from '../out/test/sign-in.mjs';
import { mainAction, speedNote, workChoice } from '../out/test/presentation.mjs';
import { parseCommand } from '../out/test/commands.mjs';

const progress = {
  profile: 'demo_haru', folder: '하루', phase: 'posts', scope_total: 10, posts_processed: 2, history_terminal: 1, discovered: 10,
  coverage_closed: false, human: 2, uncertain: 1, non_human: 0, saved: 2, filtered: 0, pending: 0, failed: 0,
};
const state = (more = {}) => ({
  version: '0.00.12',
  connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' },
  profiles: [{ username: 'demo_haru', folder: '하루' }, { username: 'demo_mina', folder: '민아' }],
  selectedProfile: 'demo_haru',
  mode: 'one',
  recovery: { current: null, saved: [], canSave: false },
  preferences: { theme: 'system' },
  activity: [],
  browser: { address: '' },
  ...more,
  run: { phase: 'idle', startedAt: null, progress: null, message: '', ...more.run },
});
const work = (name, id, disposition = 'resumable') => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition });

test('a photo is counted once at each stage it passes', () => {
  const feed = new PhotoFeed();
  feed.begin();
  const go = (id, ...steps) => steps.forEach((step) => feed.photo({ id, slide: 1, step, picture: `p${id}` }, 0));
  go('a', 'downloading', 'person', 'person', 'comparing', 'sending', 'sent');
  go('b', 'downloading', 'person', 'no_person');
  go('c', 'downloading', 'person', 'comparing', 'kept');
  const { photos } = feed.view(0);
  assert.deepEqual(photos.counts, { downloaded: 3, compared: 2, checked: 3, saved: 1, kept: 1, noPerson: 1, captioned: 0 });
  assert.deepEqual(photos.flow.map((p) => [p.id, p.stage, !!p.dropped]), [['c', 'compare', true], ['b', 'person', true], ['a', 'nas', false]]);
  assert.deepEqual(photos.latest, ['pa']);
  // A photo that was given up with its post does not stay on the ribbon.
  go('d', 'downloading');
  go('e', 'downloading');
  assert.ok(!feed.view(0).photos.flow.some((p) => p.id === 'd'));
});

test('a saved photo passes the last stage when its caption was written', () => {
  const feed = new PhotoFeed();
  feed.photo({ id: 'a', slide: 2, step: 'sent', picture: 'pa', sha256: 'aa', person: 0.9, posted: 5 }, 10);
  assert.equal(feed.view(10).photos.uncaptioned, undefined, 'nothing tells about captions here');
  const report = (more) => ({ at: 20, written: 0, away: false, done: [], ...more });
  assert.equal(feed.captions(report({ now: { sha256: 'aa', slot: 1, since: 20, text: '흰 셔츠를' } }), 21), false);
  const name = (slot) => ({ name: `컴퓨터 ${slot}`, seconds: 3 });
  let { photos } = feed.view(21, undefined, name);
  assert.deepEqual(photos.now, { id: 'a', src: 'pa', slide: 2, person: 0.9, posted: 5, step: 'sent', caption: { text: '흰 셔츠를', writing: true, computer: '컴퓨터 1', seconds: 3 } });
  assert.deepEqual([photos.uncaptioned, photos.counts.captioned, photos.flow.map((p) => p.stage)], [1, 0, ['caption']]);
  const done = report({ written: 1, done: [{ sha256: 'aa', slot: 1, at: 30, ms: 2800, reason: '', text: '흰 셔츠를 입은 사람' }] });
  assert.equal(feed.captions(done, 31), true);
  assert.equal(feed.captions(done, 32), false, 'the same report counts once');
  ({ photos } = feed.view(32, undefined, name));
  assert.deepEqual([photos.uncaptioned, photos.counts.captioned, photos.now.caption.seconds, photos.now.caption.writing], [0, 1, 2.8, false]);
  // The next photo that can be seen takes its place.
  feed.photo({ id: 'b', slide: 1, step: 'comparing', picture: 'pb' }, 40);
  assert.equal(feed.view(41).photos.now.id, 'b');
});

test('numbers from before 0.00.14 are put in the order of the work', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'collections-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'collections.json');
  const old = { downloaded: 64, compared: 64, checked: 51, saved: 43, kept: 12, noPerson: 8, captioned: 39 };
  writeFileSync(path, JSON.stringify({ collections: { 7: { counts: old } }, profiles: {} }));
  const { counts } = new Collections(path).of('7');
  assert.deepEqual([counts.downloaded, counts.checked, counts.compared, counts.saved], [64, 63, 55, 43]);
});

test('the numbers of a collection go on after a pause and after the app was closed', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'collections-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'collections.json');
  const first = new Collections(path);
  const feed = new PhotoFeed();
  feed.begin(first.of('new:1'));
  first.of('new:1').elapsed = 60_000;
  const go = (into, id, ...steps) => steps.forEach((step) => into.photo({ id, slide: 1, step, sha256: `s${id}` }, 0));
  go(feed, 'a', 'downloading', 'person', 'comparing', 'sending', 'sent');
  go(feed, 'b', 'downloading', 'person', 'comparing');
  feed.posts(0, 0);
  feed.posts(6, 30_000);
  feed.end(30_000);
  first.rename('new:1', '7');
  first.saved('demo_haru', '7', 5);
  first.write();
  const again = new Collections(path);
  const later = new PhotoFeed();
  later.begin(again.of('7'));
  go(later, 'b', 'downloading', 'person', 'comparing', 'sending', 'sent');
  const { photos, perPost } = later.view(0);
  assert.deepEqual([photos.counts.downloaded, photos.counts.compared, photos.counts.saved, perPost, again.of('7').elapsed], [2, 2, 2, 5_000, 60_000]);
  assert.equal(again.of('7').waiting.length, 2);
  assert.deepEqual(again.last('demo_haru'), { at: 5, saved: 1 });
});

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
  assert.deepEqual(hostCommands(now, { type: 'resume' }), [{ type: 'restore', campaignId: '1' }, { type: 'resume' }]);
  backend.close();
});

/** A backend whose host answers with `on`, by the type of the request. */
function hosted(first, on = {}, own = new Own()) {
  const sent = [];
  const backend = new EngineBackend({ own });
  const controller = {
    busy: false,
    state: first,
    async execute(request) {
      sent.push(request.type);
      const next = on[request.type]?.();
      if (next) this.state = next;
      backend.publish(this.state);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(first);
  return { backend, controller, sent };
}

test('a server that was away at the start is asked again, and the work goes on', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const connection = { phase: 'error', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const own = new Own();
  own.change({ autoResume: true, working: true });
  let there = false;
  const { backend, sent } = hosted(state({ connection }), {
    'check-connection': () => (there ? state({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } }) : undefined),
  }, own);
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
  assert.deepEqual([run.state, run.situation, engine.problem, own.settings.working], ['waiting', 'server_away', undefined, true]);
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
  assert.equal(own.settings.working, false);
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
  assert.deepEqual([run.state, run.situation, sent.includes('resume'), own.settings.working], ['waiting', 'network_away', false, true]);
  way = true;
  await pass(20);
  assert.deepEqual([sent.at(-1), backend.view().run.state], ['resume', 'working']);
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
  outage.begins('server_away', 3, now);
  assert.ok(outage.away, 'so does the owner');
  outage.begins('server_away', 4, now);
  assert.ok(outage.away, 'a finished post starts the count again');
  for (const situation of ['server_busy', 'posts_unread', 'too_many_requests', undefined]) assert.equal(awayOf({ phase: 'needs_attention', situation }), undefined);
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'server_lost' }), 'server_away');
  assert.equal(awayOf({ phase: 'needs_attention', situation: 'network_away' }), 'network_away');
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
  now = state({ ...running, processing: { uncertain_threshold: 0.291 } });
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
  let speed = 'normal';
  let refusing = false;
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => {
      if (path !== '/speed') return { status: 404 };
      if (method === 'PUT' && refusing) return { status: 0 };
      if (method === 'PUT') ({ speed } = body);
      return { status: 200, body: { speed, offers, used: [] } };
    },
  });
  const recovery = { current: work('demo_haru', '1'), saved: [], canSave: true };
  const day = { phase: 'paused', progress, waitReason: 'pace_limit', retryAt: new Date(Date.now() + 20 * 36e5).toISOString() };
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

test('a faster choice on another computer ends the wait of this one, too', async () => {
  let speed = 'normal';
  let faster = 0;
  const offers = ['slow', 'normal', 'fast'].map((name) => ({ speed: name, minutes_for_100_posts: 30, posts_a_day: 300 }));
  const library = new Library(async ({ path }) => (path === '/speed' ? { status: 200, body: { speed, offers, used: [] } } : { status: 404 }), () => {}, async () => void faster++);
  await library.begin();
  for (const [next, times] of [['normal', 0], ['fast', 1], ['slow', 1], ['normal', 2]]) {
    speed = next;
    await library.begin();
    assert.deepEqual([library.speed.speed, faster], [next, times]);
  }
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
  assert.deepEqual(judged.dropped, []);
  judged.add('p102', Buffer.from('x'), 0.2, true);
  assert.deepEqual(new Judged(folder).dropped.map((p) => p.score), [0.2]);
});

test('a refused choice of photos says why, and an old server has none', async () => {
  const answers = { GET: { status: 200, body: { choice: 'person', any_trace_from: 0.291, person_from: 0.4 } }, PUT: { status: 409, body: { code: 'conflict', message: 'Active work blocks processing configuration activation.' } } };
  const library = new Library(async ({ method, path }) => (path === '/captions' ? { status: 404 } : answers[method]), () => {});
  await library.begin();
  assert.deepEqual([library.choice.choice, library.counts], ['person', undefined]);
  assert.match(await library.choose('any_trace'), /받는 중에는 바꿀 수 없습니다/);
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
  assert.equal(await library.choose('any_trace', 0.2), undefined);
  assert.deepEqual([asked, library.choice.any_trace_from], [[{ choice: 'any_trace', any_trace_from: 0.2 }], 0.2]);
  answers.PUT = { status: 422, body: { code: 'invalid_request' } };
  assert.match(await library.choose('any_trace', 0.1), /이전 버전이면 업데이트/);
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
  for (const address of ['app://muselens/photo/kept/../x/1.jpg', 'app://muselens/photo/kept/demo_haru/../../x', 'file:///etc/passwd'])
    assert.equal(pictures.read(address), undefined);
});

test('the sign-in opens by itself once, and the work goes on after it', () => {
  const guide = new SignIn();
  const home = 'https://www.instagram.com/';
  assert.equal(guide.next(false, ''), undefined);
  assert.equal(guide.next(true, ''), 'open');
  assert.equal(guide.next(true, ''), undefined);
  assert.equal(guide.next(true, SIGN_IN), undefined);
  assert.equal(guide.next(true, 'https://www.instagram.com/challenge/1/'), undefined);
  assert.equal(guide.next(true, home), 'go-on');
  // The same question right after it is not answered again and again.
  const work = (from, to) => [from, to].forEach((now) => guide.works(now));
  for (const from of [0, 5 * 60_000]) {
    work(from, from + 4 * 60_000);
    assert.equal(guide.next(true, home), 'open');
    assert.equal(guide.next(true, SIGN_IN), undefined);
    assert.equal(guide.next(true, home), undefined);
  }
  // It worked for a while, so this question is a new one.
  work(20 * 60_000, 40 * 60_000);
  guide.next(true, SIGN_IN);
  assert.equal(guide.next(true, home), 'go-on');
});

test('what was done is told in plain words, and nothing sounds like a limit that is none', () => {
  const told = (entry) => viewFromState(state({ activity: [{ id: 1, at: '2027-01-01T00:00:00Z', level: 'info', message: 'Slide 1', ...entry }] })).history.map(({ tone, text }) => `${tone} ${text}`);
  assert.deepEqual(told({ news: 'list_read', count: 1204 }), ['ok 받을 포스트 1,204개를 찾았습니다']);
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
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(begin);
  return { controller, sent };
};
const soon = () => new Promise((done) => setTimeout(done, 80));

test('work that the owner paused does not go on by itself after a restart', async () => {
  const own = new Own();
  own.change({ autoResume: true });
  const backend = new EngineBackend({ own });
  const { controller } = simulated(backend, state());
  controller.set({ run: { phase: 'working', startedAt: '2026-01-01T00:00:00Z', progress } });
  assert.equal(own.settings.working, true);
  backend.command({ type: 'pause' });
  controller.set({ run: { phase: 'working' } });
  controller.set({ run: { phase: 'stopping' } });
  controller.set({ run: { phase: 'paused' }, recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
  assert.equal(own.settings.working, false);
  backend.close();
  const again = new EngineBackend({ own });
  const { sent } = simulated(again, state({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } }));
  await soon();
  assert.deepEqual(sent, []);
  again.close();
});

test('work that was going on when the app closed goes on, unless the owner did something first', async () => {
  for (const first of [false, true]) {
    const own = new Own();
    own.change({ autoResume: true, working: true });
    const backend = new EngineBackend({ own });
    const { controller, sent } = simulated(backend, state());
    backend.command({ type: first ? 'pause' : 'dismiss' });
    controller.set({ recovery: { current: work('demo_haru', '1'), saved: [], canSave: true } });
    await soon();
    assert.deepEqual(sent, first ? [] : ['resume']);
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

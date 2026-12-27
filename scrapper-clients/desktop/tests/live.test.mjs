import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { historyLine, problemOf } from '../out/test/messages.mjs';
import { PhotoFeed } from '../out/test/photos.mjs';
import { Collections } from '../out/test/collections.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Judged } from '../out/test/judged.mjs';
import { Library } from '../out/test/library.mjs';
import { Own } from '../out/test/own.mjs';
import { Pictures } from '../out/test/pictures.mjs';
import { SignIn, SIGN_IN } from '../out/test/sign-in.mjs';
import { mainAction, workChoice } from '../out/test/presentation.mjs';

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
  go('a', 'downloading', 'comparing', 'person', 'person', 'sending', 'sent');
  go('b', 'downloading', 'comparing', 'person', 'no_person');
  go('c', 'kept');
  const { photos } = feed.view(0);
  assert.deepEqual(photos.counts, { downloaded: 2, compared: 3, checked: 2, saved: 1, kept: 1, noPerson: 1, captioned: 0 });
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

test('the numbers of a collection go on after a pause and after the app was closed', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'collections-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'collections.json');
  const first = new Collections(path);
  const feed = new PhotoFeed();
  feed.begin(first.of('new:1'));
  first.of('new:1').elapsed = 60_000;
  const go = (into, id, ...steps) => steps.forEach((step) => into.photo({ id, slide: 1, step, sha256: `s${id}` }, 0));
  go(feed, 'a', 'downloading', 'comparing', 'person', 'sending', 'sent');
  go(feed, 'b', 'downloading', 'comparing');
  feed.posts(0, 0);
  feed.posts(6, 30_000);
  feed.end(30_000);
  first.rename('new:1', '7');
  first.saved('demo_haru', '7', 5);
  first.write();
  const again = new Collections(path);
  const later = new PhotoFeed();
  later.begin(again.of('7'));
  go(later, 'b', 'downloading', 'comparing', 'person', 'sending', 'sent');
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
  assert.equal(judged.read('app://scrapper/judged/../x'), undefined);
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
  for (const address of ['app://scrapper/photo/kept/../x/1.jpg', 'app://scrapper/photo/kept/demo_haru/../../x', 'file:///etc/passwd'])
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
  const told = (message) => historyLine(message, 'info')?.text;
  assert.equal(told('Profile list read: 1204 posts to look at.'), '받을 포스트 1,204개를 찾았습니다');
  assert.equal(told('Slide 2: server accepted upload; archive verification remains pending.'), '2번째 사진을 NAS로 보냈습니다');
  assert.equal(told('Slide 1: SHA-256, SHA-512 and BLAKE3 calculated for 142901 bytes.'), undefined);
  assert.equal(told("The retained page reports HTTP 429 before this attempt's first navigation."), undefined);
  assert.match(told('Instagram reported a rate limit. The campaign stopped for operator review.'), /막았습니다/);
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
  for (const step of ['downloading', 'comparing', 'person', 'sending', 'sent']) backend.live.photo({ post: 'p', slide: 1, step, person: null, posted: null });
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

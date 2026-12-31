// What each connected computer does, in words, and when the server is asked for it.
process.env.TZ = 'Asia/Seoul';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { besideEachOther, computersView } from '../out/test/computers.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';

const NOW = Date.parse('2027-01-05T15:00:00+09:00');
const EVENING = '2027-01-05T08:00:00Z';
const mac = { id: 'a', name: 'Mac', own: true, online: true, last_seen: '2027-01-05T05:59:50Z' };
const pc = { id: 'b', name: '작업실 PC', own: false, online: true, last_seen: '2027-01-05T05:59:50Z' };
const work = { username: 'demo_jiwoo', folder: '지우', post: 3, posts: 350 };
const idle = { state: 'idle', postsDone: 0 };
const words = (computer, run = idle, old) => {
  const [{ state, words: said, profile, done, total }] = computersView({ computers: [computer], old }, run, {}, NOW);
  return [state, said, profile, done, total];
};
const of = (...more) => ['demo_jiwoo', ...(more.length ? more : [3, 350])];

test('another computer is told as the server knows it', () => {
  const its = (more, waiting) => words({ ...pc, work: { ...work, ...more }, ...(waiting ? { waiting } : {}) });
  assert.deepEqual(words(pc), ['idle', '받는 일이 없습니다', undefined, undefined, undefined]);
  assert.deepEqual(its({}), ['working', '받는 중', ...of()]);
  assert.deepEqual(its({ post: undefined, posts: undefined }), ['working', '받는 중', ...of(undefined, undefined)], 'an unknown number is not zero');
  assert.deepEqual(its({}, { reason: 'limit', until: EVENING }), ['resting', '쉬는 중 · 17:00까지', ...of()]);
  assert.deepEqual(its({}, { reason: 'stopped' }), ['needs_you', '확인 필요', ...of()]);
  assert.deepEqual(its({ reason: 'rate_limited', until: '2027-01-05T22:00:00Z' }), ['resting', '쉬는 중 · 내일 07:00까지', ...of()]);
  // A pause gives the work back, so that it waits for a moment and then for any computer.
  assert.deepEqual(its({ reason: 'scheduled', until: '2027-01-05T06:00:30Z' }), ['stopped', '멈춤', ...of()]);
  assert.deepEqual(its({ reason: 'waiting_for_computer' }), ['stopped', '멈춤', ...of()]);
  assert.deepEqual(its({ reason: 'paused' }), ['stopped', '일시정지', ...of()]);
  assert.equal(its({ reason: 'signed_out' })[0], 'needs_you');
  assert.equal(its({ reason: 'saving' })[0], 'saving');
  assert.equal(its({ reason: 'computer_not_answering' })[0], 'unknown');
  assert.deepEqual(its({ reason: 'of_a_newer_server' }), ['stopped', '멈춤', ...of()]);
});

test('one that is closed says since when, and an old answer says nothing about now', () => {
  const closed = (last_seen) => words({ ...pc, online: false, last_seen, work })[1];
  assert.equal(closed('2027-01-04T23:12:00Z'), '오늘 08:12부터 꺼짐');
  assert.equal(closed('2027-01-04T14:40:00Z'), '어제 23:40부터 꺼짐');
  assert.equal(closed('2027-01-02T22:20:00Z'), '1월 3일 07:20부터 꺼짐');
  assert.equal(closed('2026-12-28T22:20:00Z'), '2026년 12월 29일 07:20부터 꺼짐', 'also of the last year');
  assert.equal(closed(undefined), '꺼져 있음');
  assert.deepEqual(words({ ...pc, work }, idle, 'no_answer').slice(0, 3), ['unknown', '서버가 답하지 않아 모름', undefined]);
  assert.deepEqual(words({ ...pc, work }, idle, 'asking')[1], '확인하는 중');
});

test('this computer is told as it is now, and not as the server heard of it last', () => {
  const run = { state: 'working', profile: 'demo_haru', folder: '하루', postsDone: 151, postsTotal: 212 };
  const mine = (more, old) => words({ ...mac, work }, { ...run, ...more }, old);
  const haru = ['demo_haru', 151, 212];
  assert.deepEqual(mine({}), ['working', '받는 중', ...haru]);
  assert.deepEqual(mine({}, 'no_answer'), ['working', '받는 중', ...haru], 'also without the server');
  assert.deepEqual(mine({ pause: { situation: 'rest', from: NOW, until: Date.parse(EVENING) } }), ['resting', '쉬는 중 · 17:00까지', ...haru]);
  assert.deepEqual(mine({ state: 'waiting', until: Date.parse(EVENING) }), ['resting', '쉬는 중 · 17:00까지', ...haru]);
  assert.deepEqual(mine({ state: 'paused' }), ['stopped', '일시정지', ...haru]);
  assert.deepEqual(mine({ state: 'needs_you', situation: 'sign_in' }), ['needs_you', '로그인 필요', ...haru]);
  // It has just ended here, and the server did not hear of it yet.
  assert.deepEqual(mine({ state: 'done' })[0], 'idle');
  assert.deepEqual(words({ ...mac, work: { ...work, reason: 'saving' } }, { ...run, state: 'done' })[0], 'saving');
});

test('three stand beside each other, this one first, and one alone has no row', () => {
  const all = (...computers) => computersView({ computers }, idle, { demo_jiwoo: 'face' }, NOW);
  const gone = (id, name, last_seen) => ({ id, name, own: false, online: false, last_seen });
  const row = (...computers) => besideEachOther(all(...computers)).map(({ name }) => name);
  assert.deepEqual(row(mac), []);
  assert.deepEqual(besideEachOther(undefined), []);
  assert.deepEqual(row(pc, mac), ['Mac', '작업실 PC']);
  assert.deepEqual(row(gone('c', '가', '2026-01-01T00:00:00Z'), gone('d', '하', '2027-01-04T00:00:00Z'), pc, mac), ['Mac', '작업실 PC', '하']);
  assert.equal(all({ ...pc, work })[0].face, 'face');
  assert.equal(all({ ...pc, name: 'This Windows PC' })[0].name, '다른 PC');
});

/** The app beside a server whose answer about the computers can be changed. */
function app(t) {
  t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: NOW });
  const it = { answer: { status: 200, body: { computers: [mac, { ...pc, work }] } }, seen: true, asked: 0 };
  it.backend = new EngineBackend({
    seen: () => it.seen,
    askLibrary: async ({ path }) => (path === '/computers' ? ((it.asked += 1), it.answer) : { status: 404 }),
  });
  t.after(() => it.backend.close());
  const state = {
    version: '0.00.10', connection: { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true }, profiles: [], selectedProfile: '', mode: 'all',
    recovery: { current: null, saved: [], canSave: false }, run: { phase: 'idle', startedAt: null, progress: null }, preferences: { extensiveTracing: false }, activity: [], browser: { address: '' },
  };
  it.backend.host = { controller: { state, enrolled: true, busy: false, execute: async () => ({ ok: true, message: '' }) }, setHandsOn() {} };
  it.publish = (phase) => it.backend.publish({ ...state, connection: { ...state.connection, phase } });
  it.after = async (seconds) => {
    for (let n = 0; n < seconds; n++) {
      t.mock.timers.tick(1000);
      await new Promise((done) => setImmediate(done));
    }
  };
  it.now = () => it.backend.view().computers?.map(({ words }) => words);
  it.publish('ready');
  return it;
}

test('the server is asked three times a minute, and only while the window is there to be looked at', async (t) => {
  const it = app(t);
  await it.after(1);
  assert.deepEqual([it.asked, it.now()], [1, ['받는 일이 없습니다', '받는 중']]);
  await it.after(60);
  assert.equal(it.asked, 4);
  it.seen = false;
  await it.after(600);
  assert.equal(it.asked, 4);
  assert.deepEqual(it.now()[1], '확인하는 중');
  // The command line asks at once, with the window minimized.
  assert.equal((await it.backend.computers())[1].words, '받는 중');
  assert.equal(it.asked, 5);
  it.seen = true;
  await it.after(20);
  assert.equal(it.asked, 6);
});

test('a server that does not answer for a while leaves the others unknown, until it is back', async (t) => {
  const it = app(t);
  await it.after(1);
  it.answer = { status: 0, body: null };
  await it.after(30);
  assert.equal(it.now()[1], '받는 중', 'one answer less is no news');
  await it.after(60);
  assert.deepEqual(it.now(), ['받는 일이 없습니다', '서버가 답하지 않아 모름']);
  it.answer = { status: 200, body: { computers: [mac, pc] } };
  await it.after(20);
  assert.deepEqual(it.now(), ['받는 일이 없습니다', '받는 일이 없습니다']);
});

test('with a server from before this the app is as it was, and says nothing of it', async (t) => {
  const it = app(t);
  await it.after(1);
  // It was put back to the version before.
  it.answer = { status: 404, body: { code: 'route_unknown', message: '' } };
  await it.after(20);
  const view = it.backend.view();
  assert.equal(view.computers, undefined);
  assert.equal(view.said, undefined);
  const asked = it.asked;
  await it.after(300);
  assert.equal(it.asked, asked, 'it is not asked again and again');
  assert.equal(await it.backend.computers(), undefined);
  // The newer one is there again.
  it.answer = { status: 200, body: { computers: [mac, pc] } };
  it.publish('error');
  it.publish('ready');
  await it.after(1);
  assert.equal(it.now().length, 2);
});

test('an answer that cannot be read shows nothing', async (t) => {
  const it = app(t);
  it.answer = { status: 200, body: { computers: [null, { id: 1 }, mac] } };
  await it.after(1);
  assert.equal(it.now().length, 1);
  it.answer = { status: 200, body: 'later' };
  await it.after(20);
  assert.equal(it.now(), undefined);
});

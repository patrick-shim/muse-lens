// How this computer tells the server its state, does what was asked of it from elsewhere, and asks
// the same of another one.
process.env.TZ = 'Asia/Seoul';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { computersView, ownState } from '../out/test/computers.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';

const NOW = Date.parse('2027-01-05T15:00:00+09:00');
const PC = '11111111-2222-4333-8444-555555555555';
const mac = { id: 'a', name: 'Mac', own: true, online: true };
const pc = { id: PC, name: '작업실 PC', own: false, online: true };
const idle = { state: 'idle', postsDone: 0 };

test('what it says of itself is what its own screen says, and it takes only what can be pressed here', () => {
  const says = (run, more = {}) => {
    const { stands, words, takes } = ownState({ run: { ...idle, ...run }, engine: { connection: 'connected', choices: [] }, ...more }, NOW);
    return [stands, words, takes];
  };
  const stopped = { engine: { connection: 'connected', choices: [], unfinished: { canResume: true } } };
  assert.deepEqual(says({}), ['idle', '받는 일이 없습니다', []]);
  assert.deepEqual(says({ state: 'working' }), ['working', '받는 중', ['pause']]);
  assert.deepEqual(says({ state: 'working', step: 'stop' })[2], [], 'it is pausing already');
  assert.deepEqual(says({ state: 'paused' }, stopped), ['stopped', '일시정지', ['resume']]);
  assert.deepEqual(says({ state: 'needs_you', situation: 'sign_in' }, stopped), ['needs_you', '로그인 필요', []], 'somebody has to sign in there');
  assert.deepEqual(says({}, { update: { state: 'ready', now: true } })[2], ['update']);
  assert.deepEqual(says({ state: 'working' }, { update: { state: 'installing' } }), ['resting', '새 버전으로 바꾸는 중', []]);
});

test('another computer shows the same numbers as its own screen, whatever the server recorded', () => {
  const shows = (work, said) => {
    const [{ profile, folder, done, total }] = computersView({ computers: [{ ...pc, work, said }] }, idle, {}, NOW);
    return [profile, folder, done, total];
  };
  const says = (run) => ownState({ run: { ...idle, ...run }, engine: { connection: 'connected', choices: [] } }, NOW);
  const run = { state: 'working', profile: 'demo_jiwoo', folder: '지우', postsDone: 20, postsTotal: 444 };
  const recorded = { username: 'demo_jiwoo', folder: '지우', post: 12, posts: 444 };
  for (const state of ['working', 'waiting', 'paused', 'needs_you']) assert.deepEqual(shows(recorded, says({ ...run, state })), ['demo_jiwoo', '지우', 20, 444], state);
  // Before its list was read it has no number of its own.
  assert.deepEqual(shows(recorded, says({ ...run, postsDone: 0, postsTotal: undefined })), ['demo_jiwoo', '지우', 12, 444]);
  // The server hears of the next profile a little later.
  assert.deepEqual(shows({ ...recorded, username: 'demo_sora', folder: '소라' }, says(run)), ['demo_jiwoo', undefined, 20, 444]);
  assert.deepEqual(shows(recorded, says({})), [undefined, undefined, undefined, undefined]);
  assert.deepEqual(shows(recorded, { stands: 'working', words: '받는 중', takes: [] }), ['demo_jiwoo', '지우', 12, 444]);
  assert.deepEqual(says({ ...run, state: 'done' }).work, undefined);
});

test('another computer is told by its own words, and reads as asked until it is done', () => {
  const its = (more) => {
    const [{ state, words, takes, profile }] = computersView({ computers: [{ ...pc, ...more }] }, idle, {}, NOW);
    return [state, words, takes, profile];
  };
  const said = { stands: 'working', words: '받는 중', takes: ['pause', 'of_a_newer_app'] };
  const work = { username: 'demo_jiwoo', folder: '지우', reason: 'signed_out' };
  assert.deepEqual(its({ said, work }), ['working', '받는 중', ['pause'], 'demo_jiwoo']);
  assert.deepEqual(its({ said: { ...said, stands: 'of_a_newer_app' } })[0], 'unknown');
  assert.deepEqual(its({ said, ordered: { order: 'pause', state: 'waiting' } }), ['working', '일시정지하는 중', undefined, undefined]);
  assert.deepEqual(its({ said, ordered: { order: 'of_a_newer_server', state: 'waiting' } })[1], '받는 중');
});

/** The app beside a server that wants to hear its state, unless `can` says otherwise. */
function app(t, { can = ['say_state', 'order_computer'], ok = true, own = new Own() } = {}) {
  t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: NOW });
  const it = { told: [], orders: [], done: [], order: undefined, status: 200, asked: { status: 200, body: {} }, computers: [mac, pc] };
  it.backend = new EngineBackend({
    own,
    seen: () => false,
    ordered: async (command) => (it.done.push(command.type), ok ? { ok } : { ok, message: '지금은\n멈출 수 없습니다.' }),
    askVersion: async () => ({ status: 200, body: { version: '0.00.70', can } }),
    askLibrary: async ({ method, path, body }) => {
      if (path === '/computers') return { status: 200, body: { computers: it.computers } };
      if (method === 'POST' && path.endsWith('/order')) return it.orders.push([path, body.order]), it.asked;
      if (path !== '/computers/own/state') return { status: 404 };
      it.told.push(body);
      if (it.status === 200 && body.ended) it.order = undefined;
      return { status: it.status, body: it.order ? { order: it.order } : {} };
    },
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
  it.publish('ready');
  return it;
}

test('it is told three times a minute, also with the window hidden, and not to a server that does not want it', async (t) => {
  const it = app(t);
  await it.after(2);
  assert.deepEqual(it.told, [{ stands: 'idle', words: '받는 일이 없습니다', takes: [] }]);
  await it.after(60);
  assert.equal(it.told.length, 4);
});

test('a server from before this hears nothing of it', async (t) => {
  const old = app(t, { can: [] });
  await old.after(60);
  assert.deepEqual(old.told, []);
  assert.match((await old.backend.command({ type: 'order-computer', computer: PC, order: 'pause' })).message, /업데이트/);
  assert.deepEqual(old.orders, []);
});

test('an order is done once like a press here, and its end is told until the server heard it', async (t) => {
  const it = app(t);
  it.order = { id: 'one', order: 'pause' };
  await it.after(2);
  assert.deepEqual([it.done, it.told.length, it.told[1].ended], [['pause'], 2, { id: 'one', done: true }]);
  assert.match(it.backend.view().said, /다른 컴퓨터에서 일시정지/);
  it.order = { id: 'two', order: 'update' };
  await it.after(18);
  assert.deepEqual(it.done, ['pause'], 'not before it asks again');
  await it.after(3);
  assert.deepEqual(it.done, ['pause', 'update-now']);
  // The answer to the state came, and the end did not get there.
  it.order = { id: 'three', order: 'resume' };
  const { push } = it.told;
  it.told.push = function (body) {
    it.status = body.ended && !this.lost ? ((this.lost = true), 503) : 200;
    return push.call(this, body);
  };
  await it.after(30);
  assert.deepEqual(it.done, ['pause', 'update-now', 'resume']);
  assert.equal(it.told.filter(({ ended }) => ended?.id === 'three').length, 2);
});

test('an update that ended the app before it could tell is told as done, and not begun again', async (t) => {
  const own = new Own();
  const before = app(t, { own });
  before.order = { id: 'one', order: 'update' };
  await before.after(2);
  before.backend.close();
  t.mock.timers.reset();
  const it = app(t, { own });
  it.order = { id: 'one', order: 'update' };
  await it.after(2);
  assert.deepEqual([it.done, it.told[1].ended], [[], { id: 'one', done: true }]);
});

test('one that cannot be done says why in one line', async (t) => {
  const it = app(t, { ok: false });
  it.order = { id: 'one', order: 'pause' };
  await it.after(2);
  assert.deepEqual(it.told[1].ended, { id: 'one', done: false, words: '지금은 멈출 수 없습니다.' });
  assert.equal(it.backend.view().said, undefined);
});

test('another computer is asked from here, and it is said when it did not do it', async (t) => {
  const it = app(t);
  const order = () => it.backend.command({ type: 'order-computer', computer: PC, order: 'pause' });
  await it.after(1);
  await it.backend.computers();
  it.computers = [mac, { ...pc, ordered: { order: 'pause', state: 'waiting' } }];
  assert.deepEqual(await order(), { ok: true });
  assert.deepEqual(it.orders, [[`/computers/${PC}/order`, 'pause']]);
  assert.match(it.backend.view().said, /작업실 PC에 일시정지를 전했습니다/);
  it.computers = [mac, { ...pc, ordered: { order: 'pause', state: 'refused', words: '로그인이 필요합니다.' } }];
  await it.backend.computers();
  assert.match(it.backend.view().said, /작업실 PC에서 일시정지를 하지 못했습니다. 로그인이 필요합니다./);
  it.asked = { status: 409, body: { code: 'computer_away', message: '' } };
  const { ok, message } = await order();
  assert.equal(ok, false);
  assert.ok(message.length > 10 && !message.includes('computer_away'), message);
});

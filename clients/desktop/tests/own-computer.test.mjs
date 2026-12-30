// The name of this computer at the server, and that it leaves the server when its owner says so.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';

const REFUSED = { phase: 'error', situation: 'connection_refused' };
const settled = () => new Promise((done) => setTimeout(done, 5));

/** The app beside a server that knows this one as "Mac". */
async function app(t, { can = ['name_computer', 'leave_server'], own = new Own(), run = {} } = {}) {
  const it = { own, asked: [], name: 'Mac', connected: true, answers: {} };
  const state = {
    version: '0.00.10', connection: { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true }, profiles: [], selectedProfile: '', mode: 'all',
    recovery: { current: null, saved: [], canSave: false }, run: { phase: 'idle', startedAt: null, progress: null, ...run }, preferences: { extensiveTracing: false }, activity: [], browser: { address: '' },
  };
  it.backend = new EngineBackend({
    own,
    seen: () => false,
    askVersion: async () => ({ status: 200, body: { version: '0.00.70', ...(can ? { can } : {}) } }),
    askLibrary: async ({ method, path, body }) => {
      if (path === '/computers') return { status: 200, body: { computers: [{ id: 'a', name: it.name, own: true, online: true }] } };
      if (!path.startsWith('/computers/own')) return { status: 404 };
      it.asked.push([method, path, body]);
      const answer = it.answers[path];
      if (answer) {
        it.connected = answer.connected ?? it.connected;
        return answer;
      }
      if (path.endsWith('name')) return { status: 200, body: { name: (it.name = body.name) } };
      it.connected = false;
      return { status: 200, body: { disconnected: true } };
    },
  });
  t.after(() => it.backend.close());
  it.publish = (connection) => it.backend.publish(Object.assign(state, { connection: { ...state.connection, situation: undefined, ...connection } }));
  const execute = async ({ type }) => {
    if (type === 'check-connection') it.publish(it.connected ? { phase: 'ready' } : REFUSED);
    return { ok: true, message: '' };
  };
  it.backend.host = { controller: { state, enrolled: '/bootstrap.toml', busy: false, execute }, setHandsOn() {} };
  it.publish({ phase: 'ready' });
  await settled();
  return it;
}

test('the owner gives this computer another name, and it is proposed when it connects again', async (t) => {
  const it = await app(t);
  assert.deepEqual(it.backend.view().serverCan, ['name_computer', 'leave_server']);
  assert.deepEqual(await it.backend.command({ type: 'computer-name', name: '거실 Mac' }), { ok: true });
  assert.deepEqual(it.asked, [['PUT', '/computers/own/name', { name: '거실 Mac' }]]);
  const view = it.backend.view();
  assert.match(view.said, /거실 Mac/);
  assert.deepEqual([view.computers[0].name, view.engine.joining.computer], ['거실 Mac', '거실 Mac']);
  it.answers['/computers/own/name'] = { status: 409, body: { code: 'computer_name_taken', message: '' } };
  const refused = await it.backend.command({ type: 'computer-name', name: 'PC' });
  assert.match(refused.message, /이미 쓰는 이름/);
  assert.equal(it.backend.view().engine.joining.computer, '거실 Mac');
});

test('this computer leaves the server, and that is told as no fault, also after a restart', async (t) => {
  const it = await app(t);
  assert.deepEqual(await it.backend.command({ type: 'disconnect' }), { ok: true });
  assert.deepEqual(it.asked, [['POST', '/computers/own/disconnect', {}]]);
  const left = ({ engine }) => [engine.connection, engine.trouble, engine.joining.needed, engine.joining.problem, engine.joining.server];
  const gone = ['needs_code', undefined, true, undefined, 'http://nas.home:8081'];
  assert.deepEqual(left(it.backend.view()), gone);
  assert.match(it.backend.view().said, /연결을 끊었습니다/);
  const again = await app(t, { own: it.own });
  again.own.change({ left: true });
  again.publish(REFUSED);
  assert.deepEqual(left(again.backend.view()), gone);
  // Connected anew, a refusal is a fault again.
  again.publish({ phase: 'enrolling' });
  again.publish({ phase: 'ready' });
  again.publish(REFUSED);
  assert.equal(again.backend.view().engine.connection, 'problem');
  assert.match(again.backend.view().engine.joining.problem, /받아 주지 않습니다/);
});

test('the server of before at another address is told as that, once', async (t) => {
  const it = await app(t);
  it.publish({ phase: 'enrolling' });
  assert.equal(it.backend.view().engine.joining.moved, undefined);
  it.publish({ phase: 'ready', moved: true, server: 'http://192.168.0.20:8081' });
  const { said, engine } = it.backend.view();
  assert.match(said, /서버의 새 주소로 바꿨습니다/);
  assert.deepEqual([engine.joining.moved, engine.joining.server], [true, 'http://192.168.0.20:8081']);
});

test('it stays connected while it collects, and when the server did not hear of it', async (t) => {
  const busy = await app(t, { run: { phase: 'working' } });
  const refused = await busy.backend.command({ type: 'disconnect' });
  assert.match(refused.message, /먼저 일시정지/);
  assert.deepEqual(busy.asked, []);
  const it = await app(t);
  const path = '/computers/own/disconnect';
  it.answers[path] = { status: 0, body: null };
  const lost = await it.backend.command({ type: 'disconnect' });
  assert.equal(lost.ok, false);
  assert.deepEqual([it.own.state.left, it.backend.view().engine.connection], [undefined, 'connected']);
  // Only the answer was lost.
  it.answers[path] = { status: 0, body: null, connected: false };
  assert.deepEqual(await it.backend.command({ type: 'disconnect' }), { ok: true });
  assert.equal(it.backend.view().engine.connection, 'needs_code');
});

test('a server from before this is asked for neither', async (t) => {
  const it = await app(t, { can: false });
  assert.equal(it.backend.view().serverCan, undefined);
  for (const command of [{ type: 'disconnect' }, { type: 'computer-name', name: 'Mac' }]) assert.equal((await it.backend.command(command)).ok, false);
  assert.deepEqual(it.asked, []);
});

test('the app knows by the same names what a server can do', () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
  const server = [...read('../../../server/crates/core/src/base/features.rs').matchAll(/"([a-z]+_[a-z_]+)"/g)].map(([, name]) => name);
  const app = [.../type Feature = ([^;]+);/.exec(read('../src/shared/view.ts'))[1].matchAll(/'(\w+)'/g)].map(([, name]) => name);
  assert.deepEqual(app.sort(), [...new Set(server)].sort());
});

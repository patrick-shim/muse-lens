// The owner asks for the page of Instagram: the work lets go of it, nothing takes it away, and
// what stood still for it goes on once it is given back.
import assert from 'node:assert/strict';
import test from 'node:test';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { collecting } from '../out/test/collecting.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = { profile_username: 'demo_haru', campaign_id: '1', job_id: 'j1', disposition: 'resumable' };
const recovery = { current: work, saved: [], canSave: true };
const working = () => state({ run: { phase: 'working', progress, startedAt: new Date().toISOString() }, recovery });
const paused = (more = {}) => state({ run: { phase: 'paused', message: 'Stopped by the operator.', progress, ...more }, recovery });

function app(begins, t, parts = {}) {
  let now = begins;
  const sent = [];
  const hands = [];
  const own = new Own();
  const backend = new EngineBackend({ own, ...parts });
  t.after(() => backend.close());
  const show = (next) => backend.publish((now = next));
  backend.host = {
    used: 0,
    touched() { return this.used; },
    setHandsOn: (...told) => hands.push(told.join()),
    controller: {
      busy: false,
      get state() { return now; },
      async execute({ type }) {
        sent.push(type);
        if (type === 'stop') show(state({ run: { phase: 'stopping', progress }, recovery }));
        if (type === 'resume') show(working());
        return { ok: true, message: '' };
      },
    },
  };
  show(now);
  return { backend, sent, hands, show, own, ask: (type) => backend.command({ type }) };
}

test('the page is lent once the work has let go of it, and the work goes on afterwards', async (t) => {
  const { backend, sent, hands, show, own, ask } = app(working(), t);
  assert.equal((await ask('open-instagram')).ok, true);
  assert.deepEqual([sent, backend.view().engine.byHand, backend.view().engine.instagram, hands.at(-1)], [['stop'], 'soon', 'watch', 'false,false']);
  show(paused());
  const { engine } = backend.view();
  assert.deepEqual([engine.byHand, engine.instagram, hands.at(-1)], ['open', 'needed', 'true,true']);
  const shown = collecting(backend.view(), Date.now());
  assert.deepEqual([shown.title, shown.signIn, shown.way], ['인스타그램 화면을 직접 쓰는 중', true, false]);
  assert.match(shown.lead, /하던 일을 이어서 합니다/);
  // Closed now, the app would take the work up when it opens again.
  assert.equal(own.state.working, true);
  assert.equal((await ask('open-instagram')).code, 'nothing_to_do');
  assert.equal((await ask('close-instagram')).ok, true);
  assert.deepEqual([sent, backend.view().engine.byHand, hands.at(-1)], [['stop', 'resume'], undefined, 'false,false']);
  assert.equal((await ask('close-instagram')).code, 'nothing_to_do');
});

test('what the owner decides meanwhile counts: a pause stays one, and work that begins takes the page', async (t) => {
  const { backend, sent, show, ask } = app(working(), t);
  await ask('open-instagram');
  await ask('pause');
  show(paused());
  assert.doesNotMatch(collecting(backend.view(), Date.now()).lead, /이어서/, 'nothing is promised that does not come');
  await ask('close-instagram');
  assert.equal(sent.includes('resume'), false);
  await ask('open-instagram');
  assert.equal((await ask('resume')).ok, true);
  assert.deepEqual([backend.view().engine.byHand, backend.view().run.state], [undefined, 'working']);
});

test('a rest runs on while the page is lent', async (t) => {
  const { backend, sent, ask } = app(paused({ retryAt: new Date(Date.now() + 60_000).toISOString() }), t);
  await ask('open-instagram');
  assert.deepEqual([backend.view().engine.byHand, backend.view().run.state], ['open', 'waiting']);
  assert.match(collecting(backend.view(), Date.now()).lead, /이어서/);
  await ask('close-instagram');
  assert.deepEqual([sent, backend.view().run.state], [[], 'waiting']);
});

test('a faster choice leaves the page with the owner, and the rest is looked at once it is given back', async (t) => {
  let speed = 'normal';
  const retryAt = new Date(Date.now() + 8 * 36e5).toISOString();
  const askLibrary = async ({ method, path, body }) => {
    if (path !== '/speed') return { status: 404 };
    if (method === 'PUT') ({ speed } = body);
    return { status: 200, body: { speed, offers: [{ speed: 'normal' }, { speed: 'fast' }], used: [], posts_from: retryAt } };
  };
  const { backend, sent, ask } = app(paused({ waitReason: 'pace_limit', retryAt }), t, { askLibrary });
  await new Promise((done) => setTimeout(done, 5));
  await ask('open-instagram');
  await backend.command({ type: 'speed', speed: 'fast' });
  assert.deepEqual([backend.view().engine.byHand, sent], ['open', []]);
  await ask('close-instagram');
  await new Promise((done) => setTimeout(done, 5));
  assert.deepEqual([backend.view().engine.byHand, sent], [undefined, ['stop', 'resume']]);
});

test('after a question of Instagram the work goes on, and a forgotten page is given back', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: 1_800_000_000_000 });
  const { backend, sent, ask } = app(state({ run: { phase: 'needs_attention', situation: 'check_screen', progress }, recovery }), t);
  await ask('open-instagram');
  t.mock.timers.tick(9 * 60_000);
  backend.host.used = Date.now();
  t.mock.timers.tick(9 * 60_000);
  assert.deepEqual([backend.view().engine.byHand, sent], ['open', []]);
  t.mock.timers.tick(2 * 60_000);
  for (let i = 0; i < 20 && backend.view().engine.byHand; i++) await new Promise((done) => setImmediate(done));
  assert.deepEqual([backend.view().engine.byHand, sent], [undefined, ['resume']]);
});

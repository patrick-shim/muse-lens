// What goes on by itself, and what only the owner may start. The server decides about every wait.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AppSettings } from '../out/test/app-settings.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = (name, id, disposition = 'resumable') => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition });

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

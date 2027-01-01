/** The computer was restarted or shut down, and the app begins with it: what goes on by itself and what waits. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AppSettings } from '../out/test/app-settings.mjs';
import { collecting } from '../out/test/collecting.mjs';
import { ownState } from '../out/test/computers.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { sentence } from '../out/test/presentation.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = (name, id) => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition: 'resumable' });

/** A backend whose host answers with `on`, by the type of the request. */
function hosted(first, on, own, settings, renewed = false) {
  const sent = [];
  const backend = new EngineBackend({ own, settings, renewed });
  const controller = {
    busy: false,
    state: first,
    async execute(request) {
      sent.push(request.type);
      this.state = on[request.type]?.(this.state) ?? this.state;
      backend.publish(this.state);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(first);
  return { backend, controller, sent };
}

/** The app begins with what it kept. The server answers at once. */
async function begunAgain(t, kept, { recovery = { current: null, saved: [], canSave: false }, settings = new AppSettings(), renewed = false } = {}) {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const own = new Own();
  own.change(kept);
  const profiles = ['demo_haru', 'demo_bom'].map((username) => ({ username }));
  const working = (now) => state({ ...now, run: { phase: 'working', progress, startedAt: new Date().toISOString() } });
  const { backend, sent } = hosted(state({ profiles, recovery, mode: 'one', selectedProfile: 'demo_haru' }), {
    'set-mode': (now) => state({ ...now, mode: 'all', selectedProfile: '' }),
    start: working,
    resume: working,
  }, own, settings, renewed);
  for (let i = 0; i < 90; i++) {
    t.mock.timers.tick(1_000);
    for (let turn = 0; turn < 20; turn++) await Promise.resolve();
  }
  backend.close();
  t.mock.timers.reset();
  return { sent: sent.filter((type) => ['start', 'resume', 'retry'].includes(type)), own };
}
const stood = { current: work('demo_haru', '1'), saved: [], canSave: true };

test('after the computer began again unfinished work goes on without any setting, and paused work waits', async (t) => {
  assert.deepEqual((await begunAgain(t, { working: true }, { recovery: stood })).sent, ['resume']);
  assert.deepEqual((await begunAgain(t, { paused: true }, { recovery: stood })).sent, []);
  // It needed a login, or its owner did not want to wait for it.
  assert.deepEqual((await begunAgain(t, {}, { recovery: stood })).sent, []);
  const off = new AppSettings();
  off.change('auto_resume', false);
  assert.deepEqual((await begunAgain(t, { working: true }, { recovery: stood, settings: off })).sent, []);
});

test('with the setting off, work that nobody paused is not called paused, and the owner can turn the setting on', () => {
  const at = Date.now();
  const settings = new AppSettings();
  settings.change('auto_resume', false);
  const own = new Own();
  own.change({ working: true });
  const stands = state({ mode: 'one', selectedProfile: 'demo_haru', recovery: stood, run: { phase: 'paused', progress } });
  const { backend } = hosted(stands, {}, own, settings);
  const now = () => collecting(backend.view(), at);
  assert.equal(backend.view().run.closed, true);
  assert.match(now().title, /받다가 멈춤/);
  assert.doesNotMatch(now().title + sentence(backend.view()) + ownState(backend.view()).words, /일시정지/);
  assert.deepEqual(now().notices.find(({ key }) => key === 'closed')?.action.does, { type: 'auto-resume', on: true });
  assert.deepEqual(ownState(backend.view()).takes, ['resume']);
  settings.change('auto_resume', true);
  assert.equal(now().notices.some(({ key }) => key === 'closed'), false);
  backend.close();

  // The owner paused it, so that is what it is.
  const paused = hosted(stands, {}, new Own(), settings).backend;
  assert.equal(paused.view().run.closed, undefined);
  assert.match(sentence(paused.view()), /일시정지/);
  paused.close();
});

test('work that the app was closed in is paused once its owner says so', async () => {
  const settings = new AppSettings();
  settings.change('auto_resume', false);
  const own = new Own();
  own.change({ working: true });
  const { backend } = hosted(state({ mode: 'one', selectedProfile: 'demo_haru', recovery: stood, run: { phase: 'paused', progress } }), {}, own, settings);
  await backend.command({ type: 'pause' });
  assert.equal(backend.view().run.closed, undefined);
  backend.close();
});

test('the computer went down between two profiles: the next has its turn, unless the owner had paused', async (t) => {
  const chosen = { names: ['demo_bom', 'demo_haru'], left: ['demo_haru'] };
  assert.deepEqual((await begunAgain(t, { chosen })).sent, ['start']);
  assert.deepEqual((await begunAgain(t, { chosen, paused: true })).sent, []);
  // The present one waits for its owner, and so do those behind it.
  assert.deepEqual((await begunAgain(t, { chosen }, { recovery: stood })).sent, []);
  assert.deepEqual((await begunAgain(t, { chosen: { names: ['demo_haru'], left: [] } })).sent, []);
  // Of all profiles, nobody's work was left.
  assert.deepEqual((await begunAgain(t, { everybody: true })).sent, ['start']);
});

test('work that was tried in vain is kept for the next start, and work that needs its owner is not', () => {
  for (const [situation, kept] of [['page_ended', true], ['sign_in', false], ['paused', false]]) {
    const own = new Own();
    const ran = (n, phase, more) => state({ run: { phase, progress, startedAt: new Date(n).toISOString(), ...more }, recovery: stood });
    const { backend, controller } = hosted(ran(1, 'working'), {}, own, new AppSettings());
    const tells = (now) => backend.publish((controller.state = now));
    for (let n = 1; n < 8; n++) {
      tells(ran(n, 'working'));
      tells(ran(n, 'needs_attention', { situation }));
    }
    assert.equal(backend.view().run.state === 'waiting', false, situation);
    assert.equal(own.state.working, kept, situation);
    backend.close();
  }
});

test('after an update unfinished work goes on whatever was chosen for the start, and paused work waits', async (t) => {
  const settings = new AppSettings();
  settings.change('auto_resume', false);
  const after = async (kept) => (await begunAgain(t, kept, { recovery: stood, settings, renewed: true })).sent;
  assert.deepEqual(await after({ working: true }), ['resume']);
  assert.deepEqual(await after({ paused: true }), []);
});

/** The app begins with work of before that it cannot take up yet. */
function heldUp(t, disposition, execute) {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const own = new Own();
  own.change({ working: true });
  const backend = new EngineBackend({ own, settings: new AppSettings() });
  const recovery = { ...stood, current: { ...stood.current, disposition } };
  const sent = [];
  const controller = {
    busy: false,
    state: state({ mode: 'one', selectedProfile: 'demo_haru', recovery, run: { phase: 'paused', progress } }),
    async execute({ type }) {
      sent.push(type);
      return execute({ type, sent, works: () => backend.publish((this.state = state({ ...this.state, run: { phase: 'working', progress, startedAt: new Date().toISOString() } }))) });
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(controller.state);
  const pass = async (seconds) => {
    for (let i = 0; i < seconds; i++) {
      t.mock.timers.tick(1_000);
      for (let turn = 0; turn < 10; turn++) await Promise.resolve();
    }
  };
  return { own, backend, sent, pass, run: () => backend.view().run };
}
const refused = { ok: false, message: '' };

test('work of before that cannot be taken up at once waits and is not called paused', async (t) => {
  let there = false;
  const { backend, pass, run } = heldUp(t, 'resumable', ({ works }) => (there ? (works(), { ok: true, message: '' }) : refused));
  assert.deepEqual([run().state, run().situation], ['waiting', 'again']);
  // Longer than the first tries go on.
  await pass(5 * 60);
  assert.equal(run().state, 'waiting');
  there = true;
  await pass(11 * 60);
  assert.equal(run().state, 'working');
  backend.close();
});

test('a server that cannot say for long what became of the work is asked on, and in the end its owner is told', async (t) => {
  const { backend, pass, run, sent } = heldUp(t, 'needs_attention', () => refused);
  await pass(5 * 60);
  assert.equal(run().state, 'waiting');
  await pass(3 * 60 * 60);
  const asked = sent.length;
  assert.notEqual(run().state, 'waiting');
  await pass(60 * 60);
  assert.equal(sent.length, asked);
  backend.close();
});

test('its owner pauses work of before that has yet to be taken up', async (t) => {
  const { backend, own, pass, run, sent } = heldUp(t, 'resumable', () => refused);
  assert.equal((await backend.command({ type: 'pause' })).ok, true);
  const asked = sent.length;
  await pass(20 * 60);
  assert.deepEqual([run().state, own.state.working, own.state.paused, sent.length], ['paused', false, true, asked]);
  backend.close();
});

test('what waited for something that was away is paused once its owner says so, also after a restart', async () => {
  const ended = (situation) => state({ mode: 'one', selectedProfile: 'demo_haru', recovery: stood, run: { phase: 'needs_attention', situation, progress } });
  const own = new Own();
  const { backend } = hosted(ended('storage_lost'), {}, own, new AppSettings());
  const told = () => [backend.view().run.state, backend.view().run.situation];
  assert.equal(told()[0], 'needs_you');
  own.change({ paused: true });
  assert.deepEqual(told(), ['paused', undefined]);
  backend.close();
  // What needs its owner is still told.
  const other = hosted(ended('sign_in'), {}, own, new AppSettings()).backend;
  assert.deepEqual([other.view().run.state, other.view().run.situation], ['needs_you', 'sign_in']);
  other.close();
});

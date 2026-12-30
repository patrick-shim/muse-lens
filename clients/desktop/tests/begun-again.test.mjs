/** The computer was restarted or shut down, and the app begins with it: what goes on by itself and what waits. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AppSettings } from '../out/test/app-settings.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = (name, id) => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition: 'resumable' });

/** A backend whose host answers with `on`, by the type of the request. */
function hosted(first, on, own, settings) {
  const sent = [];
  const backend = new EngineBackend({ own, settings });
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
async function begunAgain(t, kept, { recovery = { current: null, saved: [], canSave: false }, settings = new AppSettings() } = {}) {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const own = new Own();
  own.change(kept);
  const profiles = ['demo_haru', 'demo_bom'].map((username) => ({ username }));
  const working = (now) => state({ ...now, run: { phase: 'working', progress, startedAt: new Date().toISOString() } });
  const { backend, sent } = hosted(state({ profiles, recovery, mode: 'one', selectedProfile: 'demo_haru' }), {
    'set-mode': (now) => state({ ...now, mode: 'all', selectedProfile: '' }),
    start: working,
    resume: working,
  }, own, settings);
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

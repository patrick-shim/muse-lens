// Work that ended for a reason nobody can do anything about is tried again before the owner hears of it.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const MINUTE = 60;
/** A collection of one profile whose resume or retry goes on `going`. */
function collection(t, answers = {}) {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout', 'Date'] });
  const startedAt = new Date().toISOString();
  const kept = (disposition = 'resumable') => ({ current: disposition ? { profile_username: 'demo_haru', campaign_id: '1', job_id: 'j1', disposition } : null, saved: [], canSave: true });
  const working = state({ run: { phase: 'working', progress, startedAt }, recovery: kept() });
  const own = new Own();
  const sent = [];
  const backend = new EngineBackend({ own });
  const controller = {
    busy: false,
    state: working,
    async execute({ type }) {
      sent.push(type);
      const next = type === 'resume' || type === 'retry' ? working : answers[type]?.();
      if (next) this.state = next;
      backend.publish(this.state);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(working);
  const ended = (situation, disposition) =>
    state({ run: { phase: 'needs_attention', progress, startedAt, ...(situation ? { situation } : {}) }, recovery: kept(disposition) });
  return {
    own,
    sent,
    ended,
    ends: (...how) => backend.publish((controller.state = ended(...how))),
    run: () => backend.view().run,
    close: () => backend.close(),
    async pass(seconds) {
      for (let i = 0; i < seconds; i++) {
        t.mock.timers.tick(1_000);
        for (let turn = 0; turn < 5; turn++) await Promise.resolve();
      }
    },
  };
}

for (const situation of ['problem', undefined, 'posts_unread', 'list_unread', 'server_unread'])
  test(`the end "${situation}" is tried three times, and only then told`, async (t) => {
    const { own, sent, ends, run, pass, close } = collection(t);
    for (const [time, minutes] of [[1, 10], [2, 20], [3, 40]]) {
      ends(situation);
      assert.deepEqual([run().state, run().situation, own.state.working], ['waiting', 'again', true]);
      assert.ok(run().triesAt > Date.now() + 60_000, 'it is told when');
      await pass((minutes - 1) * MINUTE);
      assert.equal(sent.length, time - 1, 'Instagram is left alone meanwhile');
      await pass(2 * MINUTE);
      assert.deepEqual([sent.length, run().state], [time, 'working']);
    }
    ends(situation);
    // It is not done, and the next start of the app tries it anew.
    assert.deepEqual([run().state, run().situation, own.state.working], ['needs_you', situation ?? 'problem', true]);
    await pass(3 * 60 * MINUTE);
    assert.equal(sent.length, 3);
    close();
  });

test('what only a person can solve is told at once and left alone', async (t) => {
  const { sent, ends, run, pass, close } = collection(t);
  for (const situation of ['sign_in', 'check_screen', 'page_language', 'restricted', 'page_changed', 'rate_limit_stopped', 'gave_up', 'profile_private', 'taken_over']) {
    ends(situation);
    assert.deepEqual([run().state, run().situation], ['needs_you', situation]);
    await pass(2 * 60 * MINUTE);
    // The page to sign in may be shown, but nothing goes on.
    assert.deepEqual(sent.filter((type) => type !== 'navigate'), [], situation);
  }
  close();
});

test('work that failed for good begins anew by itself', async (t) => {
  const { sent, ends, run, pass, close } = collection(t);
  ends('server_lost', 'retryable_failed');
  await pass(30);
  assert.deepEqual([sent, run().state], [['retry'], 'working']);
  close();
});

test('a server that cannot say yet what became of the work is asked again', async (t) => {
  let asked = 0;
  const all = collection(t, { 'refresh-profiles': () => all.ended('server_lost', ++asked < 3 ? 'needs_attention' : 'resumable') });
  all.ends('server_lost', 'needs_attention');
  assert.equal(all.run().state, 'waiting');
  await all.pass(3 * MINUTE);
  assert.deepEqual([asked, all.sent.at(-1), all.run().state], [3, 'resume', 'working']);
  all.close();
});

test('nothing goes on that was cancelled meanwhile', async (t) => {
  const { own, sent, ends, run, pass, close } = collection(t);
  ends('problem', 'cancelled');
  await pass(30 * MINUTE);
  assert.deepEqual([sent, run().state, own.state.working], [[], 'needs_you', false]);
  close();
});

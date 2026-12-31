/** How far work is that goes on after a stop or in another run, and how long it still takes. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Collections } from '../out/test/collections.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { progress, state } from './fixtures/host-state.mjs';

const work = (name, id) => ({ profile_username: name, campaign_id: id, job_id: `j${id}`, disposition: 'resumable' });

test('posts that an earlier run took do not make this one look fast', (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: 0 });
  const running = (more) => state({ run: { phase: 'working', progress: { ...progress, history_terminal: 0, posts_processed: 0, ...more }, startedAt: new Date(0).toISOString() } });
  const backend = new EngineBackend({ own: new Own(), collections: new Collections() });
  backend.host = { setHandsOn() {}, controller: { state: running({ phase: 'preparing', scope_total: null }) } };
  backend.publish(running({ phase: 'preparing', scope_total: null }));
  t.mock.timers.setTime(10_000);
  const seen = (taken) => {
    backend.publish(running({ scope_total: 400, discovered: 400, coverage_closed: true, posts_processed: taken }));
    const { postsDone, finish } = backend.view().run;
    return [postsDone, finish];
  };
  assert.deepEqual(seen(110), [110, undefined]);
  t.mock.timers.setTime(110_000);
  // Ten posts in a hundred seconds, and 280 are left.
  assert.deepEqual(seen(120), [120, 110_000 + 280 * 10_000]);
  backend.close();
});

test('work that goes on shows how far it was while its list is read again, also after a restart', () => {
  const recovery = { current: work('demo_haru', 7), saved: [], canSave: true };
  const running = (more, startedAt) => state({ run: { phase: 'working', progress: { ...progress, ...more }, startedAt }, recovery });
  const collections = new Collections();
  const opened = (now) => {
    const backend = new EngineBackend({ own: new Own(), collections });
    backend.host = { setHandsOn() {}, controller: { state: now } };
    backend.publish(now);
    return backend;
  };
  const first = opened(running({ scope_total: 212, discovered: 212, history_terminal: 20, posts_processed: 131 }, '2027-01-01T00:00:00Z'));
  assert.deepEqual([first.view().run.postsDone, first.view().run.postsTotal], [151, 212]);
  for (const slide of [1, 2]) first.live.photo({ post: 'p', slide, step: 'sent', person: null, posted: null });
  first.close();

  // Put aside for another profile, its place in the list tells the same.
  const aside = opened(state({ selectedProfile: 'demo_mina', recovery: { current: null, saved: [work('demo_haru', 7)], canSave: false } }));
  assert.deepEqual(aside.view().engine.choices.filter((c) => c.reached).map((c) => [c.name, c.reached]), [['demo_haru', { done: 151, total: 212 }]]);
  aside.close();

  const again = opened(state({ recovery }));
  assert.deepEqual([again.view().run.state, again.view().run.postsDone, again.view().run.postsTotal], ['paused', 151, 212]);
  // The engine counts the photos of each run from nothing.
  again.publish(running({ scope_total: 212, saved: 0 }, '2027-01-02T00:00:00Z'));
  assert.equal(again.view().saved, 2);
  const reads = { phase: 'discovery', scope_total: 12, discovered: 12, history_terminal: 12, posts_processed: 0 };
  const seen = (more) => {
    again.publish(running(more, '2027-01-01T01:00:00Z'));
    const { run, engine } = again.view();
    return [run.postsDone, run.postsTotal, run.found, engine.facts.left];
  };
  assert.deepEqual(seen({ ...reads, scope_total: null }), [151, 212, 212, undefined]);
  assert.deepEqual(seen(reads), [151, 212, 212, 61]);
  // A server of before 1.00.00 does not tell which posts are finished: the count goes on after they are passed.
  const posts = { phase: 'posts', scope_total: 214, discovered: 214, history_terminal: 20 };
  assert.deepEqual(seen({ ...posts, posts_processed: 0 }), [151, 214, 214, 63]);
  assert.deepEqual(seen({ ...posts, posts_processed: 131 }), [151, 214, 214, 63]);
  assert.deepEqual(seen({ ...posts, posts_processed: 133 }), [153, 214, 214, 61]);
  // Another profile of the same work begins at its own numbers.
  assert.deepEqual(seen({ ...reads, profile: 'demo_mina' }).slice(0, 2), [12, 12]);
  again.close();
});

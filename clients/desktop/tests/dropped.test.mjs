import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { Dropped } from '../out/test/dropped.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Pictures } from '../out/test/pictures.mjs';

const at = (t) => {
  const home = mkdtempSync(join(tmpdir(), 'dropped-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  return home;
};
const DAY = 86_400_000;

test('photos that were not saved stay for a while, with where they came from', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.UTC(2026, 11, 1) });
  const folder = join(at(t), 'dropped-photos');
  const dropped = new Dropped(folder);
  assert.deepEqual([dropped.count, dropped.photos, existsSync(folder)], [0, [], false]);
  dropped.add({ profile: 'sample.account', post: '-A_b-9', slide: 12 }, Buffer.from('one'), 0.2239);
  t.mock.timers.tick(DAY);
  dropped.add({ profile: 'other', post: '7-B', slide: 1 }, Buffer.from('two'), 0);
  dropped.add({ profile: 'other', post: '../x', slide: 1 }, Buffer.from('no'), 0.5);
  const again = new Dropped(folder);
  assert.deepEqual(
    again.photos.map(({ profile, post, slide, score, at }) => [profile, post, slide, score, at]),
    [['sample.account', '-A_b-9', 12, 0.223, Date.UTC(2026, 11, 1)], ['other', '7-B', 1, 0, Date.UTC(2026, 11, 2)]],
  );
  assert.equal(String(again.read(again.photos[0].src)), 'one');
  for (const other of ['app://muselens/dropped/../x', 'app://muselens/dropped/partial', again.photos[0].src.replace('dropped', 'judged')]) assert.equal(again.read(other), undefined);

  // The same photo again is one photo. When it was saved after all, it is none.
  again.add({ profile: 'other', post: '7-B', slide: 1 }, Buffer.from('new'), 0.1);
  assert.deepEqual([again.count, String(again.read(again.photos[1].src))], [2, 'new']);
  again.saved({ profile: 'other', post: '7-B', slide: 2 });
  assert.equal(again.count, 2);
  again.saved({ profile: 'other', post: '7-B', slide: 1 });
  assert.deepEqual([again.count, readdirSync(folder).length], [1, 1]);

  // The owner asks for one, and that stays known. The score is no part of it.
  again.asked({ profile: 'sample.account', post: '-A_b-9', slide: 1 });
  assert.equal(again.photos[0].asked, false);
  again.asked({ profile: 'sample.account', post: '-A_b-9', slide: 12 });
  again.asked({ profile: 'sample.account', post: '-A_b-9', slide: 12 });
  for (const one of [again, new Dropped(folder)]) assert.deepEqual([one.count, one.photos[0].asked, one.photos[0].score, String(one.read(one.photos[0].src))], [1, true, 0.223, 'one']);

  // Something that cannot be deleted now, as a picture that another program holds on Windows.
  again.add({ profile: 'other', post: 'held', slide: 1 }, Buffer.from('x'), 0.1);
  const held = join(folder, readdirSync(folder).find((name) => name.includes('held')));
  rmSync(held);
  mkdirSync(held);
  again.saved({ profile: 'other', post: 'held', slide: 1 });
  assert.deepEqual([again.count, existsSync(held)], [1, true]);
  rmdirSync(held);
  writeFileSync(held, 'x');
  again.saved({ profile: 'other', post: 'any', slide: 1 });
  assert.equal(existsSync(held), false, 'it does not come back with the next start');

  t.mock.timers.tick(13 * DAY + 1);
  assert.deepEqual([again.count, readdirSync(folder)], [0, []], 'two weeks are over');
  for (let i = 0; i < 305; i++) again.add({ profile: 'other', post: `p${i}`, slide: 1 }, Buffer.from('x'), 0.1);
  assert.deepEqual([again.count, readdirSync(folder).length, again.photos.some((p) => p.post === 'p4')], [300, 300, false]);
});

test('what the engine tells of a photo without a person is kept with its score', async (t) => {
  const home = at(t);
  const dropped = new Dropped(join(home, 'dropped'));
  const backend = new EngineBackend({
    pictures: new Pictures(join(home, 'pictures')),
    dropped,
    ask: async ({ method, body }) => (method === 'GET' ? { status: 200, body: { profiles: [], total: 0, next_cursor: null } } : body.slide === 1 ? { status: 200, body: { id: 7, username: 'sample.account' } } : { status: 409, body: { code: 'photo_not_dropped' } }),
  });
  t.after(() => backend.close());
  const state = {
    connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' }, profiles: [], selectedProfile: '', mode: 'one',
    recovery: { current: null, saved: [], canSave: false }, preferences: { extensiveTracing: false }, activity: [], browser: { address: '' },
    run: { phase: 'running', startedAt: 1, message: '', progress: { profile: 'sample.account', folder: null, phase: 'posts', scope_total: 1, posts_processed: 0, history_terminal: 0, discovered: 1, coverage_closed: false, human: 0, uncertain: 0, non_human: 0, saved: 0, filtered: 0, pending: 0, failed: 0 } },
  };
  backend.host = { setHandsOn() {}, controller: { busy: true, enrolled: '/b', state } };
  backend.publish(state);
  const tell = (post, step, person = null, picture = null) => backend.live.photo({ post, slide: 1, step, picture, person, outline: null, posted: null, sha256: null });
  // As `media.rs` does it: the score comes before what becomes of the photo.
  const judge = (post, person, end) => {
    tell(post, 'downloading', null, Buffer.from(post).toString('base64'));
    tell(post, 'person');
    tell(post, 'person', person);
    tell(post, end);
  };
  judge('flowers', 0.336, 'no_person');
  judge('person', 0.9, 'kept');
  judge('shadow', 0.12, 'no_person');
  assert.deepEqual(backend.review.dropped().map((p) => [p.profile, p.post, p.score]), [['sample.account', 'flowers', 0.336], ['sample.account', 'shadow', 0.12]]);
  assert.equal(backend.view().dropped, 2);
  assert.equal(String(dropped.read(backend.review.dropped()[0].src)), 'flowers');

  // An earlier try judged it: the server says so at once, without a new score.
  tell('flowers', 'downloading', null, 'eA==');
  tell('flowers', 'no_person');
  assert.equal(backend.review.dropped()[0].score, 0.336);
  const { photos } = backend.review.droppedInFiles();
  assert.deepEqual([photos.length, photos[0].post, existsSync(photos[0].file), photos[0].src], [2, 'flowers', true, undefined]);
  assert.equal(photos[0].asked, false);

  // Asked for, by the screen or the command line. Only what the server took is marked.
  const get = (slide) => backend.profiles({ method: 'POST', path: '/7/skipped/retry', body: { request_id: 'x', posts: ['flowers'], slide } });
  assert.deepEqual([(await get(9)).status, backend.review.dropped()[0].asked], [409, false]);
  assert.deepEqual([(await get(1)).status, backend.review.dropped()[0].asked], [200, true]);
  assert.equal(String(dropped.read(backend.review.dropped()[0].src)), 'flowers');
  judge('flowers', 0.5, 'sent');
  assert.deepEqual(backend.review.dropped().map((p) => p.post), ['shadow']);
});

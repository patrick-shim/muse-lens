// The numbers of a collection: each photo once, and kept over a pause and a new start.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PhotoFeed } from '../out/test/photos.mjs';
import { Collections } from '../out/test/collections.mjs';

test('a photo is counted once at each stage it passes', () => {
  const feed = new PhotoFeed();
  feed.begin();
  const go = (id, ...steps) => steps.forEach((step) => feed.photo({ id, slide: 1, step, picture: `p${id}` }, 0));
  go('a', 'downloading', 'person', 'person', 'comparing', 'sending', 'sent');
  go('b', 'downloading', 'person', 'no_person');
  go('c', 'downloading', 'person', 'comparing', 'kept');
  const { photos } = feed.view(0);
  assert.deepEqual(photos.counts, { downloaded: 3, compared: 2, checked: 3, saved: 1, kept: 1, noPerson: 1, captioned: 0 });
  assert.deepEqual(photos.flow.map((p) => [p.id, p.stage, !!p.dropped]), [['c', 'compare', true], ['b', 'person', true], ['a', 'nas', false]]);
  assert.deepEqual(photos.latest, ['pa']);
  // A photo that was given up with its post does not stay on the ribbon.
  go('d', 'downloading');
  go('e', 'downloading');
  assert.ok(!feed.view(0).photos.flow.some((p) => p.id === 'd'));
});

test('a photo with a caption never goes back to those that wait for one', () => {
  const feed = new PhotoFeed();
  const done = [];
  for (let i = 0; i < 7; i++) {
    feed.photo({ id: `p${i}`, slide: 1, step: 'sent', picture: 'x', sha256: `s${i}` }, i);
    if (i === 6) break;
    done.unshift({ sha256: `s${i}`, slot: 0, at: i, ms: 1, reason: '', text: 't' });
    feed.captions({ at: i, written: i, away: false, done: done.slice(0, 4) }, i);
  }
  // Only the last few stay on the pile, and the newest still waits.
  assert.deepEqual(feed.view(7).photos.flow.map((p) => `${p.id} ${p.stage}`), ['p5 caption', 'p4 caption', 'p3 caption', 'p2 caption', 'p6 nas']);
});

test('a saved photo passes the last stage when its caption was written', () => {
  const feed = new PhotoFeed();
  feed.photo({ id: 'a', slide: 2, step: 'sent', picture: 'pa', sha256: 'aa', person: 0.9, posted: 5 }, 10);
  assert.equal(feed.view(10).photos.uncaptioned, undefined, 'nothing tells about captions here');
  const report = (more) => ({ at: 20, written: 0, away: false, done: [], ...more });
  assert.equal(feed.captions(report({ now: { sha256: 'aa', slot: 1, since: 20, text: '흰 셔츠를' } }), 21), false);
  const name = (slot) => ({ name: `컴퓨터 ${slot}`, seconds: 3 });
  let { photos } = feed.view(21, undefined, name);
  assert.deepEqual(photos.now, { id: 'a', src: 'pa', slide: 2, person: 0.9, posted: 5, step: 'sent', caption: { text: '흰 셔츠를', writing: true, computer: '컴퓨터 1', seconds: 3 } });
  assert.deepEqual([photos.uncaptioned, photos.counts.captioned, photos.flow.map((p) => p.stage)], [1, 0, ['caption']]);
  const done = report({ written: 1, done: [{ sha256: 'aa', slot: 1, at: 30, ms: 2800, reason: '', text: '흰 셔츠를 입은 사람' }] });
  assert.equal(feed.captions(done, 31), true);
  assert.equal(feed.captions(done, 32), false, 'the same report counts once');
  ({ photos } = feed.view(32, undefined, name));
  assert.deepEqual([photos.uncaptioned, photos.counts.captioned, photos.now.caption.seconds, photos.now.caption.writing], [0, 1, 2.8, false]);
  // The next photo that can be seen takes its place.
  feed.photo({ id: 'b', slide: 1, step: 'comparing', picture: 'pb' }, 40);
  assert.equal(feed.view(41).photos.now.id, 'b');
});

test('numbers from before 0.00.14 are put in the order of the work', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'collections-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'collections.json');
  const old = { downloaded: 64, compared: 64, checked: 51, saved: 43, kept: 12, noPerson: 8, captioned: 39 };
  writeFileSync(path, JSON.stringify({ collections: { 7: { counts: old } }, profiles: {} }));
  const { counts } = new Collections(path).of('7');
  assert.deepEqual([counts.downloaded, counts.checked, counts.compared, counts.saved], [64, 63, 55, 43]);
});

test('the numbers of a collection go on after a pause and after the app was closed', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'collections-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'collections.json');
  const first = new Collections(path);
  const feed = new PhotoFeed();
  feed.begin(first.of('new:1'));
  first.of('new:1').elapsed = 60_000;
  const go = (into, id, ...steps) => steps.forEach((step) => into.photo({ id, slide: 1, step, sha256: `s${id}` }, 0));
  go(feed, 'a', 'downloading', 'person', 'comparing', 'sending', 'sent');
  go(feed, 'b', 'downloading', 'person', 'comparing');
  feed.posts(0, 0);
  feed.posts(6, 30_000);
  feed.end(30_000);
  first.rename('new:1', '7');
  first.saved('demo_haru', '7', 5);
  first.write();
  const again = new Collections(path);
  const later = new PhotoFeed();
  later.begin(again.of('7'));
  go(later, 'b', 'downloading', 'person', 'comparing', 'sending', 'sent');
  const { photos, perPost } = later.view(0);
  assert.deepEqual([photos.counts.downloaded, photos.counts.compared, photos.counts.saved, perPost, again.of('7').elapsed], [2, 2, 2, 5_000, 60_000]);
  assert.equal(again.of('7').waiting.length, 2);
  assert.deepEqual(again.last('demo_haru'), { at: 5, saved: 1 });
});

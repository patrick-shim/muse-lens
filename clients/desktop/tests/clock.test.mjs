import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Outage } from '../out/test/outage.mjs';
import { PhotoFeed } from '../out/test/photos.mjs';

test('a clock that was a day ahead and is put right delays nothing', (t) => {
  const day = 26 * 3_600_000;
  const at = Date.now();
  let [wall, ran] = [at + day, process.uptime() + 100];
  t.mock.method(Date, 'now', () => wall);
  t.mock.method(process, 'uptime', () => ran);
  const goes = (ms) => ([wall, ran] = [wall + ms, ran + ms / 1000]);
  const outage = new Outage();
  outage.begins('again', 0);
  const photos = new PhotoFeed();
  photos.pause({ reason: 'rest', seconds: 1_800 });
  assert.equal(photos.view().pause.until, at + day + 1_800_000);
  goes(60_000);
  wall -= day;
  assert.equal(outage.tellsWhen(), at + 600_000);
  assert.deepEqual([photos.view().pause.from, photos.view().pause.until], [at, at + 1_800_000]);
  goes(530_000);
  assert.equal(outage.due(), false);
  goes(15_000);
  assert.equal(outage.due(), true);
  goes(1_300_000);
  assert.equal(photos.view().pause, undefined);
});

test('a wait for the turn of another computer is told apart from a rest', () => {
  const photos = new PhotoFeed();
  photos.pause({ reason: 'turn', seconds: 200 });
  const { situation, turn } = photos.view().pause;
  assert.deepEqual([situation, turn], ['pace', true]);
  photos.pause({ reason: 'limit', seconds: 200 });
  assert.equal(photos.view().pause.turn, undefined);
});

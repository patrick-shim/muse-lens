// What the long test (tests/soak/long.sh) says at its end is believed without a second look, so it
// is tried here with runs whose trouble is known. The run itself takes hours and is no part of this.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { test } from 'node:test';
import { deck, stretches, TROUBLES } from '../tests/soak/long/plan.mjs';
import { report } from '../tests/soak/long/report.mjs';
import { growth, perPhotos } from '../tests/soak/long/verdict.mjs';

const HOUR = 3_600_000;
const looks = (value, { stretches = 2, each = 20, disk = (photos) => 40 + photos / 100 } = {}) =>
  Array.from({ length: stretches * each }, (_, i) => ({ kind: 'calm', stretch: Math.floor(i / each) * 2, photos: i * 20, databaseDisk: disk(i * 20), appMemory: value(i) }));
/** A run of seven hours in which all went well, with what is given in its place. */
const run = (more = {}) => ({
  asked: 7, began: 0, now: 7 * HOUR, ended: true, seed: 1, versions: { app: '0.00.65(1)', server: '0.00.65(1)' }, wrong: [],
  turns: [{ at: 0, kind: 'calm', group: '평소의 수집', name: 'calm-1' }, { at: 1, kind: 'trouble', group: '끊김과 고장', name: 'killed-app' }, { at: 2, kind: 'update', group: '업데이트', name: 'update-app' }],
  looks: looks((i) => 600 + (i % 7) * 10), ...more,
});
const with_ = (turn) => run({ turns: [...run().turns, { at: HOUR, kind: 'trouble', group: '끊김과 고장', name: 'database', title: 'the database is killed', ...turn }] });

test('a run without trouble passes, and any trouble is named', () => {
  assert.match(report(run()).text, /^# 긴 시험 보고: 통과\n/);
  assert.equal(report(run()).passed, true);
  for (const [some, words] of [
    [with_({ error: 'it did not come', folder: 'failed-004', mended: true }), /실패[^]*database[^]*it did not come[^]*failed-004/],
    [run({ wrong: ['missing: a/b/1 (unknown to the server)'] }), /실패[^]*사진 누락 \| ❌ 1장/],
    [run({ wrong: ['a photo is in the archive twice'] }), /실패[^]*사진 중복 \| ❌ 1건/],
    [run({ wrong: ['not in the books: x.png'] }), /실패[^]*불일치 \| ❌ 1건/],
    [with_({ hands: ['paused'] }), /확인 필요[^]*1번 \(database: paused\)/],
    [run({ looks: looks((i) => 600 + i * 20) }), /실패[^]*계속 늘어남: 앱 메모리/],
    [run({ stopped: 'the server is gone' }), /실패[^]*도중에 멈췄습니다/],
    [run({ now: HOUR }), /끝까지 돌지 않았습니다/],
    [run({ looks: looks(() => 600, { stretches: 1, each: 4 }) }), /짧아서/],
    [run({ ended: false }), /진행 중/],
  ]) {
    const { passed, text } = report(some);
    assert.equal(passed, false, text);
    assert.match(text, words);
  }
});

test('growth is what goes on, not a peak or the first minutes', () => {
  const grew = (value, more) => growth(looks(value, more), 'appMemory').grew;
  assert.equal(grew(() => 600), false);
  assert.equal(grew((i) => (i === 9 ? 3000 : 600)), false, 'one peak');
  assert.equal(grew((i) => (i % 20 === 0 ? 200 : 600)), false, 'an app that only just began');
  assert.equal(grew((i) => 600 + (i % 20) * 20), true, 'within each stretch');
  assert.equal(grew((i) => (i < 20 ? 600 : 1200)), true, 'from one stretch to the next');
  assert.equal(grew((i) => 600 + i * 50, { stretches: 1, each: 5 }), undefined, 'too few looks');
  assert.equal(growth([{ kind: 'calm', stretch: 0 }], 'appMemory'), undefined);
});

test('the database may grow with the photos, and not faster and faster', () => {
  assert.equal(perPhotos(looks(() => 1)).grew, false);
  assert.equal(perPhotos(looks(() => 1, { disk: (photos) => (photos / 50) ** 2 })).grew, true);
});

test('the hours are shared, and every trouble comes before one comes twice', () => {
  for (const hours of [0.5, 7, 72]) {
    const all = stretches(hours);
    assert.equal(Math.round(all.at(-1).until), hours * HOUR);
    assert.deepEqual(new Set(all.map(({ kind }) => kind)), new Set(['calm', 'trouble']));
  }
  // From one o'clock on, when a quiet stretch begins at the latest, it is over before the evening in
  // which the server would get the noon of another zone.
  for (let hours = 1; hours <= 100; hours++)
    for (const [i, { kind, until }] of stretches(hours).entries())
      if (kind === 'calm') assert.ok(until - (stretches(hours)[i - 1]?.until ?? 0) <= 7.5 * HOUR, `${hours} hours`);
  const names = Object.values(TROUBLES).flat();
  for (const name of names) assert.ok(existsSync(new URL(`../tests/soak/scenarios/${name}.mjs`, import.meta.url)), name);
  const next = deck(names, Math.random);
  assert.equal(new Set(names.map(next)).size, names.length);
});

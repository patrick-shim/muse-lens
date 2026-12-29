// The readings of the engine for the ticker, and what the ticker says of them.
import assert from 'node:assert/strict';
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { Machine } from '../out/test/machine.mjs';
import { bytes, tickerItems } from '../out/test/ticker.mjs';

const view = { run: { state: 'idle', postsDone: 0 }, saved: 0, engine: { connection: 'connected' } };
const soon = async (check) => {
  for (let i = 0; i < 100 && !check(); i++) await new Promise((done) => setTimeout(done, 50));
  assert.ok(check());
};

test('what was not measured is not in the ticker', () => {
  const names = (reading) => tickerItems(view, reading).map((item) => item.id);
  assert.deepEqual(names(undefined), ['work']);
  assert.deepEqual(names({ cpu: 0.1 }), ['work', 'cpu']);
  const disk = tickerItems(view, { disk: { free: 5e11, total: 1e12 } }).at(-1);
  assert.equal(disk.label, '디스크');
  assert.deepEqual(disk.parts.map((part) => part.word), ['남음']);
});

test('the work comes first, and tells only what is known', () => {
  const said = (run, more = {}) => tickerItems({ ...view, saved: 214, run: { profile: 'demo.fixture', folder: 'Demo', postsDone: 37, state: 'working', ...run }, ...more }, undefined, new Date(2026, 0, 2, 7))
    .map(({ label, parts }) => [label, ...parts.map(({ value }) => value)].join(' | '));
  const saved = '새 사진 | 214장';
  assert.deepEqual(said({ step: 'person', postsTotal: 120 }), ['demo.fixture (Demo) | 사람 확인 중', '진행 | 37/120 | 30%', saved]);
  assert.deepEqual(said({ step: 'find', found: 64 }), ['demo.fixture (Demo) | 포스트 찾는 중', '찾은 포스트 | 64개', saved]);
  const until = +new Date(2026, 0, 2, 7, 20);
  for (const run of [{ step: 'open', pause: { situation: 'rest', from: 0, until } }, { state: 'waiting', situation: 'too_many_requests', until }]) {
    const [first] = said(run);
    assert.match(first, /^demo\.fixture \(Demo\) \| .+ \| 07:20에 이어서$/);
  }
  assert.deepEqual(said({ state: 'idle', profile: undefined }), ['수집 | 할 일이 없습니다']);
});

test('sizes are short, whatever they are', () => {
  assert.deepEqual([0, 340_000, 1_200_000, 999_600, 18_400_000, 712e9, 2e12].map(bytes), ['0 KB', '340 KB', '1.2 MB', '1.0 MB', '18 MB', '712 GB', '2.0 TB']);
});

test('a high load has another color', () => {
  const tones = [0.2, 0.75, 0.95].map((cpu) => tickerItems(view, { cpu }).at(-1).tone);
  assert.deepEqual(tones, ['ok', 'warn', 'hot']);
});

test('the engine measures only while the ticker is seen', { skip: process.platform === 'win32' && 'the engine here is a script' }, async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-machine-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const engine = join(folder, 'engine.mjs');
  writeFileSync(
    engine,
    `#!${process.execPath}
import { writeFileSync } from 'node:fs';
const [, , mode, folder, option] = process.argv;
if (mode !== 'machine') process.exit(1);
console.log('{"type":"machine","cpu":0.5}');
if (option !== '--once') {
  console.log('broken');
  console.log('{"type":"covered"}');
  process.stdin.resume().on('end', () => writeFileSync(folder + '/ended', ''));
}
`,
  );
  chmodSync(engine, 0o755);
  const told = [];
  const failures = [];
  const machine = new Machine({ engine, folder, window: () => undefined, tell: (reading) => told.push(reading), failed: (error) => failures.push(error) });
  assert.deepEqual(await machine.once(), { cpu: 0.5 });
  assert.deepEqual(told, []);
  machine.watch(true);
  machine.watch(true);
  await soon(() => told.length === 2);
  assert.deepEqual(told, [{ cpu: 0.5 }, undefined]);
  machine.watch(false);
  await soon(() => { try { return readFileSync(join(folder, 'ended'), 'utf8') === ''; } catch { return false; } });
  assert.deepEqual(failures, []);
  const none = new Machine({ engine: join(folder, 'none'), folder, window: () => undefined, tell: () => {}, failed: (error) => failures.push(error) });
  assert.equal(await none.once(), undefined);
  assert.equal(failures.length, 1);
});

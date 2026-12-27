import assert from 'node:assert/strict';
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { appFolder, folderNews, forgetFormer, moveLater } from '../out/test/former.mjs';

const only = { skip: process.platform === 'win32' && 'the engine of this test is a shell script' };

/** An engine that answers each question with the next line kept for it. */
function engine(t, answers, seconds = 0) {
  const folder = mkdtempSync(join(tmpdir(), 'former-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const file = join(folder, 'engine');
  const calls = join(folder, 'calls');
  writeFileSync(calls, '');
  for (const [words, lines] of Object.entries(answers)) writeFileSync(join(folder, words.replaceAll(' ', '-')), lines.map((line) => JSON.stringify(line)).join('\n') + '\n');
  writeFileSync(
    file,
    `#!/bin/sh\nn=$(grep -cx "$*" '${calls}')\necho "$*" >> '${calls}'\nsleep ${seconds}\nf='${folder}'/$(echo "$*" | tr ' ' -)\nm=$(wc -l < "$f")\n[ $n -ge $m ] && n=$((m - 1))\nsed -n "$((n + 1))p" "$f"\n`,
  );
  chmodSync(file, 0o700);
  return { file, calls: () => readFileSync(calls, 'utf8').trim().split('\n') };
}
const due = { data: '/old', due: true, moves: true, both: false };

test('the folder is copied and then moved', only, (t) => {
  const { file, calls } = engine(t, { 'app-folder': [due], 'app-folder move': [{ data: '/new', moved: [['/old', '/new']] }] });
  const copied = [];
  const folder = appFolder(file, (data) => copied.push([data, calls().length]));
  assert.deepEqual(folder, { data: '/new', moved: [['/old', '/new']], state: 'moved' });
  assert.deepEqual(copied, [['/old', 1]]);
  assert.match(folderNews(folder), /MuseLens 폴더로 옮겼습니다/);
});

test('nothing moves while an update may go back, without a copy, or when nothing is there', only, (t) => {
  const waits = engine(t, { 'app-folder': [{ data: '/old', due: false, waits: 'update', both: false }] });
  const copy = () => assert.fail('no copy is needed');
  assert.deepEqual(appFolder(waits.file, copy), { data: '/old', moved: [], state: 'update' });
  assert.equal(folderNews({ data: '/old', moved: [], state: 'update' }), undefined);

  const full = engine(t, { 'app-folder': [due] });
  const kept = appFolder(full.file, () => { throw new Error('no space'); });
  assert.equal(kept.data, '/old');
  assert.equal(kept.state, 'kept');
  assert.deepEqual(full.calls(), ['app-folder', 'app-folder']);

  const fresh = engine(t, { 'app-folder': [{ data: '/new', due: false, both: false }] });
  assert.deepEqual(appFolder(fresh.file, copy), { data: '/new', moved: [] });
});

test('the rest of a move that was cut off is done without a copy', only, (t) => {
  const { file } = engine(t, { 'app-folder': [{ data: '/new', due: true, moves: false, both: false }], 'app-folder move': [{ data: '/new', moved: [['/a', '/b']] }] });
  assert.equal(appFolder(file, () => assert.fail('no copy')).state, 'moved');
});

test('a problem is told by where the data is', only, (t) => {
  const after = (moved) => appFolder(engine(t, { 'app-folder': [due], 'app-folder move': [{ moved: [], ...moved }] }).file, () => {}).state;
  assert.equal(after({ data: '/old', problem: 'not_allowed', why: 'busy' }), 'kept');
  assert.equal(after({ data: '/old', problem: 'settings' }), 'kept');
  assert.equal(after({ data: '/new', problem: 'settings' }), 'remains');
  assert.equal(after({ data: '/new', problem: 'captions_left' }), 'captions_left');
  assert.equal(after({ data: '/new', problem: 'beside' }), 'remains');
});

test('an engine that says nothing is no reason to begin an empty folder', only, () => {
  assert.throws(() => appFolder('/bin/false', () => {}));
});

test('the app starts again once, when the update is decided and nobody notices', only, async (t) => {
  const { file } = engine(t, { 'app-folder': [{ ...due, due: false, waits: 'update' }, { ...due, due: false, waits: 'running' }] });
  let looks = 0;
  let again = 0;
  await new Promise((done) => {
    // Without this the test would end before the timer, which keeps no process alive.
    const alive = setInterval(() => {}, 1_000);
    moveLater(file, { data: '/old', moved: [], state: 'update' }, () => ++looks > 2, () => { again++; setTimeout(() => (clearInterval(alive), done()), 200); }, 60);
  });
  assert.equal(again, 1);
  assert.ok(looks > 4);
  // Every other start waits for the owner.
  moveLater('/bin/false', { data: '/old', moved: [], state: 'kept' }, () => assert.fail(), () => assert.fail(), 1);
  await new Promise((done) => setTimeout(done, 20));
});

test('an engine that answers late is asked once at a time, and nothing starts again twice or after the end', only, async (t) => {
  const { file, calls } = engine(t, { 'app-folder': [{ ...due, due: false, waits: 'update' }, due] }, 0.3);
  const waits = { data: '/old', moved: [], state: 'update' };
  const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
  let again = 0;
  moveLater(file, waits, () => true, () => again++, 10);
  for (let i = 0; !again && i < 200; i++) await sleep(50);
  await sleep(700);
  assert.equal(again, 1);
  assert.equal(calls().length, 2);

  // The app ends while the question is on its way.
  const stop = moveLater(file, waits, () => true, () => again++, 10);
  while (calls().length < 3) await sleep(10);
  stop();
  await sleep(700);
  assert.deepEqual([again, calls().length], [1, 3]);
});

test('the keys go only with the login that no longer needs them', only, async (t) => {
  const { file, calls } = engine(t, { 'app-folder forget': [[]], 'app-folder forget keys': [['a key']] });
  assert.deepEqual(await forgetFormer(file, false), []);
  assert.deepEqual(await forgetFormer(file, true), ['a key']);
  assert.deepEqual(calls(), ['app-folder forget', 'app-folder forget keys']);
});

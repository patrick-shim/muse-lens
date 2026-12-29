import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { copyBefore, finishPutBack, forgetCopies } from '../out/test/data-copy.mjs';

test('the first start of a version keeps the login and work that were there, once', (t) => {
  const base = mkdtempSync(join(tmpdir(), 'muselens-copy-'));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const data = join(base, 'InstagramScrapper');
  const login = join('Chromium', 'Partitions', 'instagram-proof-v1');
  mkdirSync(join(data, login, 'Cache'), { recursive: true });
  mkdirSync(join(data, 'dropped-photos'));
  mkdirSync(join(data, 'Operations'));
  writeFileSync(join(data, login, 'Cookies'), 'login');
  writeFileSync(join(data, login, 'Cache', 'big'), 'x');
  writeFileSync(join(data, 'Chromium', 'SingletonLock'), '');
  writeFileSync(join(data, 'Operations', 'work.json'), 'before');
  // An earlier start was interrupted while it copied.
  mkdirSync(`${data}-before-0.0.11.partial`);
  writeFileSync(join(`${data}-before-0.0.11.partial`, 'half'), '');

  const copy = copyBefore('0.0.11', data, true);
  assert.equal(copy, `${data}-before-0.0.11`);
  assert.equal(readFileSync(join(copy, login, 'Cookies'), 'utf8'), 'login');
  assert.deepEqual(readdirSync(join(copy, login)), ['Cookies']);
  assert.deepEqual(readdirSync(join(copy, 'Chromium')), ['Partitions']);
  assert.ok(!existsSync(join(copy, 'dropped-photos')), 'they would outlive their two weeks there');
  assert.ok(!existsSync(join(copy, 'half')) && !existsSync(`${copy}.partial`));

  writeFileSync(join(data, 'Operations', 'work.json'), 'after');
  assert.equal(copyBefore('0.0.11', data, true), undefined);
  assert.equal(readFileSync(join(copy, 'Operations', 'work.json'), 'utf8'), 'before');
});

test('a new computer has nothing to keep, now or at the next start', (t) => {
  const base = mkdtempSync(join(tmpdir(), 'muselens-copy-'));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const data = join(base, 'InstagramScrapper');
  assert.equal(copyBefore('0.0.11', data, false), undefined);
  mkdirSync(data);
  assert.equal(copyBefore('0.0.11', data, true), undefined);
  assert.deepEqual(readdirSync(`${data}-before-0.0.11`), []);
});

test('a copy that cannot be finished stops the start and leaves nothing half done', { skip: process.platform === 'win32' }, (t) => {
  const base = mkdtempSync(join(tmpdir(), 'muselens-copy-'));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const data = join(base, 'InstagramScrapper');
  mkdirSync(data);
  writeFileSync(join(data, 'work.json'), 'before');
  // Node copies no pipes.
  execFileSync('mkfifo', [join(data, 'pipe')]);
  assert.throws(() => copyBefore('0.0.11', data, true));
  assert.deepEqual(readdirSync(base), ['InstagramScrapper']);
});

test('data that were being put back when the power went are not replaced by an empty folder', (t) => {
  const home = mkdtempSync(join(tmpdir(), 'muselens-put-back-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const data = join(home, 'data');
  const copy = `${data}-before-0.0.12`;
  finishPutBack(data);
  mkdirSync(`${data}-updates`);
  mkdirSync(copy);
  writeFileSync(join(copy, 'login'), 'kept');
  const trial = (had_copy) => writeFileSync(join(`${data}-updates`, 'trial.json'), JSON.stringify({ copy, had_copy }));
  // A copy that was there before the update is of another time.
  trial(true);
  finishPutBack(data);
  assert.equal(existsSync(data), false);
  trial(false);
  finishPutBack(data);
  assert.equal(readFileSync(join(data, 'login'), 'utf8'), 'kept');
  mkdirSync(copy);
  finishPutBack(data);
  assert.equal(existsSync(copy), true);
});

test('once a version works, only the copy that it made stays', async (t) => {
  const home = mkdtempSync(join(tmpdir(), 'muselens-one-copy-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const data = join(home, 'MuseLens');
  const old = ['0.0.9', '0.0.44-trial', '0.0.44-former', '0.0.43.partial', '0.0.45'].map((of) => `MuseLens-before-${of}`);
  const kept = [
    'MuseLens',
    'MuseLens-before-0.0.45-trial',
    // Of a later app, before this one was installed again.
    'MuseLens-before-0.0.46-trial',
    'MuseLens-before-0.1.0',
    // Made by the owner, or not of this app.
    'MuseLens-before-holiday',
    'MuseLens-tried',
    'MuseLens-updates',
    'Other-before-0.0.9',
  ];
  for (const name of [...old, ...kept]) {
    mkdirSync(join(home, name));
    writeFileSync(join(home, name, 'login'), name);
  }
  writeFileSync(join(home, 'MuseLens-before-0.0.8'), 'a file');
  const all = readdirSync(home).sort();
  const trial = join(home, 'MuseLens-updates', 'trial.json');

  // The updater may still put a copy back.
  writeFileSync(trial, '{}');
  assert.deepEqual(await forgetCopies('0.0.45-trial', data), []);
  rmSync(trial);
  // Without a copy of its own, a version leaves the others alone.
  assert.deepEqual(await forgetCopies('0.0.47', data), []);
  // The data folder was gone when this version came: an older copy has the only login.
  mkdirSync(join(home, 'MuseLens-before-0.0.47'));
  assert.deepEqual(await forgetCopies('0.0.47', data), []);
  rmSync(join(home, 'MuseLens-before-0.0.47'), { recursive: true });
  assert.deepEqual(readdirSync(home).sort(), all);

  assert.deepEqual((await forgetCopies('0.0.45-trial', data)).sort(), [...old].sort());
  assert.deepEqual(readdirSync(home).sort(), [...kept, 'MuseLens-before-0.0.8'].sort());
  assert.deepEqual(await forgetCopies('0.0.45-trial', data), []);
});

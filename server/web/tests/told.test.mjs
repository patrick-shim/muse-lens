// The server tells some things by a name or in English in every language, and the screens and the
// command line have the words for them. Whatever it tells has to be known there.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

const read = (path) => readFile(new URL(`../../${path}`, import.meta.url), 'utf8');
const all = (text, pattern) => [...text.matchAll(pattern)].map(([, one]) => one);

test('every change that is recorded has words', async () => {
  const [list] = (await read('crates/postgres/src/base/audit.rs')).match(/const ACTIONS[^;]*;/);
  const recorded = all(list, /"([a-z_.]+)"/g);
  assert.ok(recorded.length > 50);
  const known = all(await read('web/src/server/changes.tsx'), /^ {2}'([a-z_.]+)': say\(/gm);
  assert.deepEqual(recorded.filter((one) => !known.includes(one)), []);
});

test('every reason why a collection waits has words', async () => {
  const [reasons] = (await read('crates/postgres/sql/compact/jobs/jobs_03.sql')).match(/THEN 'Cancel requested\.[^]*? AS wait_reason/);
  const told = all(reasons, /THEN\s+'([^']+)'/g);
  assert.ok(told.length > 5);
  for (const [path, pattern] of [
    ['web/src/collections/screen.tsx', /^ {2}'([^']+\.)': say\(/gm],
    ['crates/cli/src/server/jobs.rs', /Some\("([^"]+)"\) =>/g],
  ]) {
    const known = all(await read(path), pattern);
    assert.deepEqual(told.filter((one) => !known.includes(one)), [], path);
  }
});

// What check.mjs leaves out must really be untouched: every file that a check reads is named by it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checks, choose, done, seen } from './check.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const { layers } = JSON.parse(readFileSync(join(root, 'scripts/tidy.json'), 'utf8'));
const server = execFileSync('bash', [join(root, 'scripts/check-server.sh'), 'list'], { encoding: 'utf8' }).trim().split('\n');
const all = checks(layers, server);
const reading = (file) => all.filter((check) => check.reads(file)).map(({ name }) => name);

test('a path that leaves the folder of a check is one that the check looks at', () => {
  const files = execFileSync('git', ['-C', root, '-c', 'core.quotePath=false', 'ls-files', 'clients', 'ui', 'server/web'], { encoding: 'utf8' })
    .split('\n').filter((file) => /\.(rs|toml|mjs|ts|tsx|css)$/.test(file) && !file.includes('/dist/'));
  const missed = new Set();
  let met = 0;
  for (const { name, folder, reads } of all.filter((check) => check.folder)) {
    for (const file of files.filter((one) => one.startsWith(`${folder}/`))) {
      for (const [path] of readFileSync(join(root, file), 'utf8').matchAll(/(?:\.\.\/)+[\w./-]*\w/g)) {
        // A crate or a module names its file without the ending.
        const target = ['', '.ts', '.tsx', '/Cargo.toml'].map((end) => join(root, dirname(file), path) + end)
          .find((one) => existsSync(one) && statSync(one).isFile());
        const outside = target && relative(root, target);
        if (!outside || outside.startsWith('..') || outside.startsWith(`${folder}/`)) continue;
        met += 1;
        if (!reads(outside)) missed.add(`${name}: ${outside} (${file})`);
      }
    }
  }
  assert.ok(met > 30, `only ${met} paths were found`);
  assert.deepEqual([...missed], []);
});

test('a change runs what it touches and leaves out the rest', () => {
  assert.deepEqual(reading('clients/engine/src/pace/permits.rs').sort(), ['app', 'engine', 'mac', 'scripts', 'tidy', 'windows']);
  for (const name of ['typed', 'engine', 'captions', 'windows', 'mac', 'plans', 'backup']) assert.ok(reading('server/crates/core/src/lib.rs').includes(name), name);
  for (const name of ['typed', 'tables', 'setup', 'backup']) assert.ok(reading('server/crates/postgres/src/lib.rs').includes(name), name);
  assert.ok(!reading('server/crates/http/src/lib.rs').includes('engine'));
  assert.deepEqual(reading('ROADMAP.md').filter((name) => !['tidy', 'scripts'].includes(name)), []);
});

test('a check of the server that nobody described reads all of the server', () => {
  const [unknown] = checks(layers, ['brand-new']);
  assert.ok(unknown.reads('server/crates/media/src/lib.rs') && unknown.reads('server/tests/anything.sh'));
});

test('a check that passed with these files or whose files are those of the base is left out', () => {
  const [one, two, three] = ['a', 'b', 'c'].map((name) => ({ name, reads: (file) => file.startsWith(name) }));
  const base = [['a1', '1'], ['b1', '1'], ['c1', '1']];
  const now = [['a1', '1'], ['b1', '2'], ['c1', '2']];
  const before = seen(two, now);
  assert.deepEqual(choose([one, two, three], now, base, (number) => number === before).map(({ why }) => why), ['not touched', 'passed with these files', undefined]);
  // A file that went away is a change.
  assert.notEqual(seen(one, []), seen(one, base));
});

test('only what the script of the server calls ok is done', () => {
  assert.deepEqual(done(['tests', 'typed', 'plans', 'zips'], 'ok      tests:core (3s)\nFAILED  tests:http (3s)\nok      typed (4s)\nok      plans (1s)\n'), ['typed', 'plans']);
});

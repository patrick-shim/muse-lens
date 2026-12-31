// What check.mjs leaves out must really be untouched: every file that a check reads is named by it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checks, choose, done, numbered, plainly, readable, seen, short } from './check.mjs';
import { closure, modules } from './uses.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const { layers } = JSON.parse(readFileSync(join(root, 'scripts/tidy.json'), 'utf8'));
// Only root has the last three in the list of the script.
const server = [...new Set([...execFileSync('bash', [join(root, 'scripts/check-server.sh'), 'list'], { encoding: 'utf8' }).trim().split('\n'), 'backup', 'update', 'first'])];
const tracked = execFileSync('git', ['-C', root, '-c', 'core.quotePath=false', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], { encoding: 'utf8', maxBuffer: 1 << 26 }).split('\0').filter((file) => file && existsSync(join(root, file)));
const sources = new Map(tracked.map((file) => [file, readable(file) ? readFileSync(join(root, file), 'utf8') : '']));
const all = checks(layers, server, sources);
const reading = (file) => all.filter((check) => check.reads(file)).map(({ name }) => name);

test('a path that leaves the folder of a check is one that the check looks at', () => {
  const files = execFileSync('git', ['-C', root, '-c', 'core.quotePath=false', 'ls-files', 'clients', 'ui', 'server/web'], { encoding: 'utf8' })
    .split('\n').filter((file) => /\.(rs|toml|mjs|ts|tsx|css)$/.test(file) && !file.includes('/dist/'));
  const missed = new Set();
  let met = 0;
  for (const { name, folder, reads } of all.filter((check) => check.folder)) {
    // The checks of the engine share the folder, and each reads its own modules in it.
    for (const file of files.filter((one) => one.startsWith(`${folder}/`) && reads(one))) {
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
  const has = (file, yes, no) => {
    assert.ok(sources.has(file), file);
    const read = reading(file);
    for (const name of yes) assert.ok(read.includes(name), `${file} needs ${name}`);
    for (const name of no) assert.ok(!read.includes(name), `${file} does not need ${name}`);
  };
  // One module of the engine: its own tests and those of what uses it.
  has('clients/engine/src/pace/permits.rs', ['app', 'windows', 'mac', 'scripts', 'tidy', 'engine:pace', 'engine:campaign'], ['engine:base', 'engine:commands', 'typed:gallery', 'captions']);
  has('clients/engine/src/commands/mod.rs', ['engine:commands', 'engine:whole'], ['engine:campaign', 'engine:pace']);
  has('scripts/publish.sh', ['publish', 'scripts'], ['engine:pace', 'cuts']);
  // What only a screen shows has nothing to do with how photos are saved, and what saves them has.
  has('server/crates/postgres/src/screens/administration.rs', ['typed:compact_runtime', 'tests:postgres', 'plans'], ['typed:gallery', 'cuts', 'arrivals', 'backup', 'update', 'zips', 'engine:base']);
  // They only do what a trait of core asks for, and nobody names them.
  has('server/crates/postgres/src/screens/photo_catalog.rs', ['typed:compact_runtime', 'tests:postgres'], ['typed:chosen', 'cuts', 'engine:base']);
  // The health of the server tells the progress, and every server that runs has its health.
  has('server/crates/postgres/src/screens/progress.rs', ['typed:web_views', 'tests:postgres', 'plans', 'slides', 'cuts'], ['typed:gallery', 'backup', 'update', 'zips', 'engine:base']);
  has('server/crates/postgres/src/collection/jobs.rs', ['cuts', 'arrivals', 'crowd', 'typed:compact_runtime'], ['typed:gallery', 'typed:phones', 'backup']);
  has('server/crates/media/src/publishing/steps.rs', ['cuts', 'arrivals', 'media', 'tests:media'], ['typed:chosen', 'tests:cli']);
  has('server/crates/ops/src/update/mod.rs', ['update', 'backup', 'tests:ops'], ['cuts', 'typed:chosen', 'tests:media']);
  // A test that changed runs itself.
  has('server/crates/postgres/tests/gallery.rs', ['typed:gallery'], ['typed:chosen', 'cuts']);
  has('server/crates/http/tests/compact_media/cuts.rs', ['cuts'], ['arrivals', 'crowd']);
  has('server/tests/server-update.sh', ['update'], ['cuts', 'backup', 'zips']);
  has('server/tests/command-line.sh', ['commands'], ['cuts', 'backup', 'zips']);
  has('server/crates/cli/src/server/watch.rs', ['commands', 'tests:cli'], ['backup', 'zips']);
  has('server/tests/first-install.sh', ['first'], ['cuts', 'backup', 'update']);
  // What all share: the rules in core, the contracts and the structure of the database.
  for (const file of ['server/crates/core/src/lib.rs', 'server/crates/postgres/sql/compact/tables.sql'])
    for (const { name } of all) if (/^(typed|cuts|arrivals|crowd|before|plans|backup)/.test(name) && !/mover|library_check/.test(name)) assert.ok(reading(file).includes(name), `${file} needs ${name}`);
  has('server/crates/core/src/lib.rs', ['engine:pace', 'captions', 'windows', 'mac'], []);
  assert.ok(!reading('server/crates/http/src/lib.rs').some((name) => name.startsWith('engine')));
  assert.deepEqual(reading('ROADMAP.md').filter((name) => !['tidy', 'scripts'].includes(name)), []);
});

test('a check of the server that nobody described reads all of the server', () => {
  const [unknown] = checks(layers, ['brand-new'], sources);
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

test('every check of the server is there, whole or in pieces', () => {
  assert.deepEqual(short(all.filter((check) => check.server).map(({ name }) => name), all).sort(), [...server].sort());
  assert.deepEqual(short(['typed:gallery', 'cuts'], all), ['typed:gallery', 'cuts']);
});

test('the paths in the code say what uses what', () => {
  const files = new Map(Object.entries({
    'a/lib.rs': 'pub mod low;\npub mod high;\n',
    'a/low.rs': 'pub mod one;\npub mod two;\n',
    'a/low/one.rs': 'pub struct Shelf;\n#[cfg(test)]\nmod tests {\n    use crate::high::top;\n}\n',
    'a/low/two.rs': 'use super::one::Shelf;\nimpl Shelf {\n    pub fn count(&self) {}\n}\n',
    'a/low/three.rs': 'use super::one::Shelf;\nimpl b::Sums for Shelf {\n    fn sum(&self) {}\n}\n',
    'a/high/top.rs': 'use crate::{\n    low::{one as first, two::{self}},\n};\n',
    'b/lib.rs': 'fn f(shelf: muselens_a::low::one::Shelf) { shelf.count() }\n',
    'c/lib.rs': 'fn f(shelf: muselens_a::low::one::Shelf) { shelf.sum() }\n',
  }));
  const graph = modules({ a: 'a', b: 'b', c: 'c' }, files);
  const from = (name, tests) => [...closure(graph, [name], tests)].sort();
  assert.deepEqual(from('a/high/top'), ['a/high/top', 'a/low', 'a/low/one', 'a/low/two']);
  assert.deepEqual(from('a/low/one', false), ['a/low/one']);
  assert.deepEqual(from('a/low/one'), ['a/high/top', 'a/low', 'a/low/one', 'a/low/two']);
  // It names only the type, and calls what another module adds to it, also for a trait.
  assert.deepEqual(from('b'), ['a/low', 'a/low/one', 'a/low/two', 'b']);
  assert.deepEqual(from('c'), ['a/low', 'a/low/one', 'a/low/three', 'c']);
});

test('only what the script of the server calls ok is done', () => {
  assert.deepEqual(done(['tests', 'typed', 'plans', 'zips'], 'ok      tests:core (3s)\nFAILED  tests:http (3s)\nok      typed (4s)\nok      plans (1s)\n'), ['typed', 'plans']);
});

test('another version is no change, and everything beside its number is one', () => {
  const { client, server: served } = JSON.parse(readFileSync(join(root, 'release.json'), 'utf8'));
  const files = tracked.filter((file) => numbered(file));
  let met = 0;
  for (const file of files) {
    const text = readFileSync(join(root, file), 'utf8');
    const left = plainly(file, text);
    if (left !== text) met += 1;
    const packed = (version) => version.split('.').map(Number).join('.');
    // A package of somebody else may have the same number.
    const own = file.endsWith('lock.json') ? left.slice(0, left.indexOf('"node_modules/'))
      : file.endsWith('Cargo.lock') ? left.split('[[package]]').filter((one) => one.includes('name = "muselens-')).join('') : left;
    assert.ok(own, file);
    for (const { version } of [client, served]) for (const one of [version, `"${packed(version)}"`]) assert.ok(!own.includes(one), `${file}: ${one}`);
    // What stands around the numbers stays, and so does the version of a package of somebody else.
    if (file.endsWith('Cargo.lock')) assert.match(left, /name = "serde"\nversion = "\d/);
    if (file.endsWith('release.json')) assert.match(left, /"accepts_from": \d/);
    if (file.endsWith('product.rs')) assert.match(left, /DATABASE_VERSION: i64 = \d+;/);
  }
  assert.ok(met >= 14, `only ${met} files hold numbers`);
  assert.notEqual(plainly('release.json', '    "number": 1,'), plainly('release.json', '    "number": 2,'));
});

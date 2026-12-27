// One version, one name and one home. To change `name` or `repository`, edit release.json, run
// `--sync` and build server/web again, whose result is part of the repository. Only
// what people read follows the name: bundle ID, AppId, data folder and programs stay.
// `notes` tells the owner what is new in this version, in the app and beside the release. `--next`
// empties it: fill it and run `--sync`.
// `--trial 163` is for try-mac.sh and its own copy of the source: the app says that it is not a
// published one, and has the build of the published one before it, so that the next one replaces it.
// Cargo, npm and operating systems require an unpadded triplet.
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import assert from 'node:assert/strict';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = file => readFileSync(resolve(root, file), 'utf8');
const file = 'release.json';
const original = JSON.parse(read(file));
const args = process.argv.slice(2);
const next = args[0] === '--next';
const trial = args[0] === '--trial';
const write = next || trial || args[0] === '--sync';
assert(args.length === (next || trial ? 2 : write ? 1 : 0), 'release.mjs [--sync | --next 0.00.11 | --trial 163]');
function ordinal(label) {
  assert.match(label, /^(0|[1-9]\d{0,3})\.\d{2}\.\d{2}$/);
  return label.split('.').map(Number).reduce((a,n) => a * 100 + n, 0);
}
const version = next ? args[1] : original.version;
const build = trial ? Number(args[1]) : original.build + Number(next);
assert(!trial || build <= original.build, 'A trial cannot be newer than its source.');
assert(Number.isSafeInteger(build) && build > 0 && build <= 65535);
assert(next ? ordinal(version) > ordinal(original.version) : ordinal(version) > 0);
// asks_below: apps before that build wait for the owner's click. operations/README.md
const {name,repository,asks_below} = original;
assert.deepEqual(Object.keys(original).filter(key => !['version','build','notes','name','repository','asks_below'].includes(key)), []);
assert(asks_below === undefined || (Number.isSafeInteger(asks_below) && asks_below > 0 && asks_below <= original.build), 'asks_below');
const notes = next ? [] : original.notes;
assert(Array.isArray(notes) && notes.length <= 20 && notes.every(note => typeof note === 'string' && /^[^\p{Cc}]{1,200}$/u.test(note) && note === note.trim()), 'notes');
assert.match(name, /^[A-Za-z][A-Za-z0-9]{1,30}$/, 'The name is also a part of file names.');
assert.match(repository, /^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/);
const numeric = version.split('.').map(Number).join('.');
// The copy of the data that an app makes at its first start has this name.
const packaged = numeric + (trial ? '-trial' : '');
const changes = new Map();
function expect(path, text) {
  if (!existsSync(resolve(root,path)) || read(path) !== text) changes.set(path,text);
}
function replace(file, pattern, value, expected = 1) {
  let found = 0;
  const result = read(file).replace(pattern, (_, prefix) => {
    found++;
    return prefix + value;
  });
  assert.equal(found, expected, file);
  expect(file, result);
}
expect(file, JSON.stringify({version,build,notes,name,repository,asks_below},null,2)+'\n');
expect('server/crates/core/src/product.rs',
  '// Generated from release.json by scripts/release.mjs.\npub const PRODUCT_VERSION: &str = "' + version + '";\npub const PRODUCT_BUILD: i64 = ' + build + ';\n' +
  '/// What people read.\npub const PRODUCT_NAME: &str = "' + name + '";\n/// Where releases are published.\npub const PRODUCT_REPOSITORY: &str = "' + repository + '";\n');
expect('ui/src/product.ts',
  "// Generated from release.json by scripts/release.mjs.\nexport const PRODUCT_NAME = '"+name+"';\n");
function cargo(dir, packages) {
  replace(dir + '/Cargo.toml', /^(version = ")\d+\.\d+\.\d+(?=")/gm, numeric);
  replace(dir + '/Cargo.lock', /^(name = "muselens-[^"]+"\nversion = ")\d+\.\d+\.\d+(?=")/gm, numeric, packages);
}
cargo('server',9);
cargo('clients/caption-engine',2);
cargo('clients/engine',5);
// Only the project and packages[""] own the release version.
function npm(desktop) {
  replace(desktop+'package.json', /^(  "version": ")\d+\.\d+\.\d+(?=")/gm, packaged);
  const lock = desktop+'package-lock.json';
  const current = read(lock);
  const end = current.indexOf('\n    "node_modules/');
  assert(end > 0);
  const head = current.slice(0,end), pattern = /^((?:  |      )"version": ")\d+\.\d+\.\d+(?=")/gm;
  assert.equal([...head.matchAll(pattern)].length, 2);
  expect(lock,head.replace(pattern,(_,prefix)=>prefix+packaged)+current.slice(end));
}
npm('clients/desktop/');
expect('clients/desktop/src/shared/release.ts',
  "// Generated from release.json by scripts/release.mjs.\nexport const PRODUCT_VERSION = '"+version+(trial?' 개발':'')+"';\nexport const PRODUCT_BUILD = "+build+";\nexport const PRODUCT_NAME = '"+name+"';\n/** What is new in this version. */\nexport const PRODUCT_NOTES: readonly string[] = "+JSON.stringify(notes,null,2)+";\n");
for (const platform of ['windows','mac']) {
  const desktop = 'clients/' + platform + '/DesktopClient/';
  npm(desktop);
  if (platform === 'mac') expect(desktop + 'scripts/version.mjs',
    "export const candidateBuild = '"+build+"';\nexport const packageVersion = '"+packaged+"';\nexport const productVersion = '"+version+"';\n");
}
if (changes.size && !write) throw Error('Release inputs differ: '+[...changes.keys()].join(', '));
for (const [path, text] of changes) writeFileSync(resolve(root,path),text);
console.log(name+' '+version+' (build '+build+')');
await import('./names.mjs');

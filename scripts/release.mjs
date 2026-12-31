// The one place for every version: the client, the server and the database, each on its own, and
// the contract between client and server. What the numbers mean and when to raise which one is in
// VERSIONS.md. All of it is written into the source from release.json.
//   node scripts/release.mjs                         check that every file agrees
//   node scripts/release.mjs --sync                  write release.json into them
//   node scripts/release.mjs --raise                 after a change: raise the sides that changed
//   node scripts/release.mjs --build client          another build of the same stage. Also `server`, `both`
//   node scripts/release.mjs --used client           stops when that code has no build of its own
//   node scripts/release.mjs --stage 0.00.26         begin the next stage of ROADMAP.md
//   node scripts/release.mjs --next client 0.00.16   the next client. Also `server`, or `both`
//   node scripts/release.mjs --database              the next database, after its SQL changed. Needs Docker
// `stage` is the version of ROADMAP.md that is being made. A side that changed in it has to have
// its number, which the check without a mode asks of git. `--raise` keeps the notes.
// `--next` empties `notes` (Korean) and `notes_en` (English) of what it raises: fill both and run `--sync`. They tell the owner
// what is new. To change `name` or `repository`, edit release.json, run `--sync` and build
// server/web again, whose result is part of the repository. Only what people read follows the
// name: bundle ID, AppId, data folder and programs stay.
// `--trial` is for try-mac.sh and its own copy of the source: the app says that it is not a
// published one. Its build is counted like any other, so the next published one replaces it.
// Cargo, npm and operating systems require an unpadded triplet.
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = file => readFileSync(resolve(root, file), 'utf8');
const file = 'release.json';
const original = JSON.parse(read(file));
const [mode, ...args] = process.argv.slice(2);
const usage = 'release.mjs [--sync | --raise | --build client|server|both | --used client|server | --stage 0.00.26 | --next client|server|both 0.00.16 | --database | --trial]';
const wanted = { '--sync': 0, '--raise': 0, '--build': 1, '--used': 1, '--stage': 1, '--next': 2, '--database': 0, '--trial': 0 };
assert(mode === undefined || wanted[mode] === args.length, usage);
const write = mode !== undefined && mode !== '--used';
const trial = mode === '--trial';
const PARTS = ['client', 'server'];
function ordinal(label) {
  assert.match(label, /^(0|[1-9]\d{0,3})\.\d{2}\.\d{2}$/);
  return label.split('.').map(Number).reduce((a,n) => a * 100 + n, 0);
}
const only = (what, ...keys) => assert.deepEqual(Object.keys(what).filter(key => !keys.includes(key)), [], 'release.json');
const count = (value, name) => assert(Number.isSafeInteger(value) && value > 0 && value <= 65535, name);
only(original, 'name', 'repository', 'branch', 'stage', 'client', 'server', 'database');
only(original.client, 'version', 'build', 'contract', 'asks_below', 'notes', 'notes_en');
only(original.server, 'version', 'build', 'contract', 'notes', 'notes_en');
for (const part of PARTS) only(original[part].contract, 'number', 'accepts_from');
only(original.database, 'version', 'schemas', 'sql');
const release = structuredClone(original);
// The branch that work goes to. check.mjs compares with it.
assert.match(original.branch, /^[\w./-]+$/, 'branch');
const {name, repository, client, server, database} = release;
if (mode === '--stage') {
  assert(ordinal(args[0]) > ordinal(release.stage), `The stage is ${release.stage} already.`);
  release.stage = args[0];
}
/** What each side is made of. What the versions themselves are written into is no change. */
const SOURCES = {client: ['clients', 'ui'], server: ['server']};
const NO_CHANGE = ['**/tests/**', '**/tests.rs', '**/*.test.mjs', '**/*.md', 'server/crates/core/src/base/product.rs',
  'clients/desktop/src/shared/release.ts', 'clients/mac/DesktopClient/scripts/version.mjs'];
const git = (...told) => {
  const {status, stdout} = spawnSync('git', ['-C', root, ...told], {encoding: 'utf8', maxBuffer: 1 << 28});
  return status === 0 ? stdout : undefined;
};
/** The sides that changed since the stage began, but still have an earlier number. Outside of git
    nobody can tell, so it names none. */
function behind() {
  const late = PARTS.filter(part => ordinal(release[part].version) < ordinal(release.stage));
  const began = late.length ? git('log', '-1', '--format=%H', `-S"stage": "${release.stage}"`, '--', file) : undefined;
  if (began === undefined) return [];
  return late.filter(part => changed(began.trim() || 'HEAD', SOURCES[part]));
}
const changed = (since, sources) => git('diff', '--no-ext-diff', '-I^ *"?version"?(:| =) "[0-9.]+(-trial)?",?$', since, '--',
  ...sources, ...NO_CHANGE.map(path => `:(exclude,glob)${path}`));
/** The code of the server that is also in the programs of the app. */
const SHARED = ['server/generated', 'server/Cargo.toml', 'server/Cargo.lock', ...['core', 'language', 'logs', 'release', 'terminal', 'cli'].map(crate => `server/crates/${crate}`)];
/** What is put into use has a build that never meant other code, or nobody could tell the two apart. */
function used(part) {
  const {build} = release[part];
  const had = commit => { try { return JSON.parse(git('show', `${commit}:${file}`))[part].build; } catch { return undefined; } };
  const again = `Run: node scripts/release.mjs --build ${part}, and commit it.`;
  assert(git('rev-parse', 'HEAD') !== undefined, 'Needs the checkout with git.');
  assert.equal(had('HEAD'), build, `Build ${build} is not committed yet.`);
  let began = 'HEAD';
  for (const commit of git('log', '--format=%H', '--', file).split('\n').filter(Boolean)) {
    if (had(commit) !== build) break;
    began = commit;
  }
  assert(!changed(began, part === 'client' ? [...SOURCES.client, ...SHARED] : SOURCES[part]), `Build ${build} of the ${part} was other code already. ${again}`);
}
// One row of numbers for both, so a build says what came later and never means two things.
const build = Math.max(client.build, server.build) + 1;
if (mode === '--raise') for (const part of behind()) Object.assign(release[part], {version: release.stage, build});
if (mode === '--build') {
  assert([...PARTS, 'both'].includes(args[0]), usage);
  for (const part of PARTS.filter(part => [part, 'both'].includes(args[0]))) Object.assign(release[part], {version: release.stage, build});
}
if (mode === '--next') {
  const [which, version] = args;
  assert([...PARTS, 'both'].includes(which), usage);
  if (ordinal(version) > ordinal(release.stage)) release.stage = version;
  for (const part of PARTS.filter(part => which === part || which === 'both')) {
    assert(ordinal(version) > ordinal(release[part].version), `The ${part} is at ${release[part].version} already.`);
    Object.assign(release[part], {version, build, notes: [], notes_en: []});
  }
}
for (const part of PARTS) {
  const {version, build, notes, notes_en} = release[part];
  assert(ordinal(version) > 0);
  assert(ordinal(version) <= ordinal(release.stage), `The ${part} is ahead of the stage.`);
  count(build, `${part}.build`);
  for (const [name, lines] of Object.entries({notes, notes_en}))
    assert(Array.isArray(lines) && lines.length <= 20 && lines.every(note => typeof note === 'string' && /^[^\p{Cc}]{1,200}$/u.test(note) && note === note.trim()), `${part}.${name}`);
  assert(notes.length === notes_en.length, `${part}.notes is Korean and ${part}.notes_en is English: write each line in both.`);
}
// asks_below: apps before that build wait for the owner's click. operations/README.md
assert(client.asks_below === undefined || (Number.isSafeInteger(client.asks_below) && client.asks_below > 0 && client.asks_below <= original.client.build), 'asks_below');
// The version of the database is the number of its schema. The list only grows, so a number never
// means two schemas, and no database has to be told its version. Before 2 nothing was published.
const IDENTITY = 'server/crates/postgres/sql/compact/identity.sha256';
let identity = read(IDENTITY).trim();
/** The SQL that a database is made with, without its comments and line breaks: what the identity of
    a made database shows, and what it does not, which are the rights and the first rows. */
function made() {
  const setup = read('server/crates/postgres/src/base/setup.rs');
  const list = [...setup.match(/const DDL: &\[&str\] = &\[([^\]]*)\]/)[1].matchAll(/include_str!\("(?:\.\.\/)+(.*?)"\)/g)];
  assert(list.length > 5, 'setup.rs');
  const plain = path => read(`server/crates/postgres/${path}`).replace(/--.*$/gm, '').replace(/\s+/g, ' ').trim();
  const rights = [];
  const structure = list.map(([, path]) => plain(path).replace(/\b(GRANT|REVOKE) [^;]*;/g, right => (rights.push(right), '')));
  const digest = parts => createHash('sha256').update(parts.join('\n').replace(/\s+/g, ' ')).digest('hex');
  return { structure: digest(structure), unseen: digest([...rights, plain('sql/compact/runtime_access.sql'), plain('sql/compact/setup/seed.sql')]) };
}
const sql = made();
if (mode === '--database') {
  // Not what somebody noted, but what this SQL really makes.
  const {status, stdout, stderr} = spawnSync('bash', [resolve(root, 'server/tests/compact-library.sh'), '--identity'], {cwd: resolve(root, 'server'), encoding: 'utf8'});
  const now = String(stdout).trim();
  assert(status === 0 && /^[0-9a-f]{64}$/.test(now), `The database could not be made to look at it. Docker is needed.\n${stderr}`);
  if (now !== database.schemas[database.version]) {
    database.version += 1;
    database.schemas[database.version] = identity = now;
  } else {
    assert(sql.structure !== database.sql.structure || sql.unseen !== database.sql.unseen, `The schema is still that of database ${database.version}.`);
    // A server would run with a database that has the rights of before.
    assert.equal(sql.unseen, database.sql.unseen, 'The rights or the first rows of the database changed, which its identity does not show. Let identity.sql show them first, so that they get a version.');
  }
  database.sql = sql;
}
count(database.version, 'database.version');
assert.deepEqual(database.sql, sql, 'The SQL of the database changed. Its version has to be looked at: scripts/release.mjs --database');
const schemas = Object.values(database.schemas);
assert.deepEqual(Object.keys(database.schemas), schemas.map((_, index) => String(index + 2)), 'database.schemas');
assert.equal(new Set(schemas).size, schemas.length, 'A schema of before gets a new number only when it is another one.');
assert.equal(database.version, schemas.length + 1, 'database.version');
assert.equal(schemas.at(-1), identity, 'The schema changed. Raise the version of the database: scripts/release.mjs --database');
for (const part of PARTS) for (const key of ['number', 'accepts_from']) count(release[part].contract[key], `${part}.contract.${key}`);
assert(client.contract.number >= server.contract.accepts_from && server.contract.number >= client.contract.accepts_from, 'The client and the server of one source have to understand each other.');
assert.match(name, /^[A-Za-z][A-Za-z0-9]{1,30}$/, 'The name is also a part of file names.');
assert.match(repository, /^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/);
const plain = version => version.split('.').map(Number).join('.');
const numeric = {client: plain(client.version), server: plain(server.version)};
// The copy of the data that an app makes at its first start has this name.
const packaged = numeric.client + (trial ? '-trial' : '');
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
expect(file, JSON.stringify(release,null,2)+'\n');
expect(IDENTITY, identity+'\n');
expect('server/crates/core/src/base/product.rs', `// Generated from release.json by scripts/release.mjs. What the numbers mean: VERSIONS.md
use crate::base::contract::Contract;

pub const CLIENT_VERSION: &str = "${client.version}";
pub const CLIENT_BUILD: i64 = ${client.build};
pub const SERVER_VERSION: &str = "${server.version}";
pub const SERVER_BUILD: i64 = ${server.build};
/// The number of the schema in \`sql/compact\`.
pub const DATABASE_VERSION: i64 = ${database.version};
/// What each side speaks, and the oldest of the other side that it still understands.
pub const CLIENT_CONTRACT: Contract = Contract {
    number: ${client.contract.number},
    accepts_from: ${client.contract.accepts_from},
};
pub const SERVER_CONTRACT: Contract = Contract {
    number: ${server.contract.number},
    accepts_from: ${server.contract.accepts_from},
};
/// What people read.
pub const PRODUCT_NAME: &str = "${name}";
/// Where releases are published.
pub const PRODUCT_REPOSITORY: &str = "${repository}";
`);
expect('ui/src/base/product.ts',
  "// Generated from release.json by scripts/release.mjs.\nexport const PRODUCT_NAME = '"+name+"';\n"+
  "/** Where a person gets the newest release. */\nexport const NEWEST_RELEASE = 'https://github.com/"+repository+"/releases/latest';\n");
// The crates in `server` have its version, also where the client is built with them.
const CLIENT_CRATES = ['muselens-caption-engine', 'muselens-client-engine'];
function cargo(dir, part, packages) {
  replace(dir + '/Cargo.toml', /^(version = ")\d+\.\d+\.\d+(?=")/gm, numeric[part]);
  let found = 0;
  const lock = read(dir + '/Cargo.lock').replace(/^(name = "(muselens-[^"]+)"\nversion = ")\d+\.\d+\.\d+(?=")/gm, (_, prefix, crate) => {
    found++;
    return prefix + numeric[CLIENT_CRATES.includes(crate) ? 'client' : 'server'];
  });
  assert.equal(found, packages, dir);
  expect(dir + '/Cargo.lock', lock);
}
cargo('server','server',11);
cargo('clients/caption-engine','client',3);
cargo('clients/engine','client',6);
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
expect('clients/desktop/src/shared/release.ts', `// Generated from release.json by scripts/release.mjs.
export const CLIENT_VERSION = '${client.version}${trial ? ' 개발' : ''}';
export const CLIENT_BUILD = ${client.build};
export const PRODUCT_NAME = '${name}';
/** What this app speaks, and the oldest of the server that it still understands. */
export const CLIENT_CONTRACT = { number: ${client.contract.number}, accepts_from: ${client.contract.accepts_from} };
/** What is new in this version, in Korean and in English. */
export const CLIENT_NOTES = ${JSON.stringify({notes: client.notes, notes_en: client.notes_en},null,2)};
`);
for (const platform of ['windows','mac']) {
  const desktop = 'clients/' + platform + '/DesktopClient/';
  npm(desktop);
  if (platform === 'mac') expect(desktop + 'scripts/version.mjs',
    "export const candidateBuild = '"+client.build+"';\nexport const packageVersion = '"+packaged+"';\nexport const productVersion = '"+client.version+"';\n");
}
if (!write) {
  const late = behind();
  assert(!late.length, `Changed in ${release.stage}, but not raised: ${late.join(' and ')}. Run: node scripts/release.mjs --raise`);
}
if (mode === '--used') {
  assert(PARTS.includes(args[0]), usage);
  used(args[0]);
}
if (changes.size && !write) throw Error('Release inputs differ: '+[...changes.keys()].join(', '));
for (const [path, text] of changes) writeFileSync(resolve(root,path),text);
console.log(`${name} ${release.stage}: client ${client.version} (build ${client.build}), server ${server.version} (build ${server.build}), database ${database.version}`);
await import('./names.mjs');

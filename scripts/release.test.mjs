// What `release.mjs` refuses and raises, in a copy of the files that it reads and writes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const files = execFileSync('git', ['ls-files', '-co', '--exclude-standard', '-z'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 26 })
  .split('\0').filter((file) => /\.(json|toml|lock|rs|ts|mjs|sha256|plist|ps1|cs|csproj|props|swift|iss|xml|sh|sql|yml|manifest)$/.test(file));
const IDENTITY = 'server/crates/postgres/sql/compact/identity.sha256';
function copy(t) {
  const folder = mkdtempSync(join(tmpdir(), 'versions-'));
  t.after(() => rmSync(folder, { recursive: true }));
  for (const file of files) cpSync(join(root, file), join(folder, file), { recursive: true });
  const path = join(folder, 'release.json');
  const read = () => JSON.parse(readFileSync(path, 'utf8'));
  return {
    read,
    file: (name) => join(folder, name),
    edit: (change) => { const release = read(); change(release); writeFileSync(path, JSON.stringify(release, null, 2) + '\n'); },
    run: (...args) => {
      const { status, stderr } = spawnSync(process.execPath, [join(folder, 'scripts/release.mjs'), ...args], { cwd: dirname(path), encoding: 'utf8' });
      return status === 0 ? 'ok' : stderr;
    },
  };
}

test('only the side that is raised changes, and builds never repeat', (t) => {
  const { read, run, file } = copy(t);
  const before = read();
  const product = () => readFileSync(file('server/crates/core/src/base/product.rs'), 'utf8');
  assert.equal(run(), 'ok');
  assert.equal(run('--next', 'server', '8.00.00'), 'ok');
  const server = read();
  assert.deepEqual(server.client, before.client);
  assert.deepEqual(server.server, { ...before.server, version: '8.00.00', build: Math.max(before.client.build, before.server.build) + 1, notes: [], notes_en: [] });
  assert.match(product(), /SERVER_VERSION: &str = "8\.00\.00"/);
  assert.ok(product().includes(`CLIENT_VERSION: &str = "${before.client.version}"`));
  assert.equal(run('--next', 'client', '7.00.00'), 'ok');
  assert.deepEqual([read().client.version, read().client.build], ['7.00.00', server.server.build + 1]);
  assert.deepEqual(read().server, server.server);
  assert.equal(run(), 'ok');
  assert.match(run('--next', 'server', '7.00.00'), /already/);
});

test('a side that changed in a stage has to have its number', (t) => {
  const { read, run, edit, file } = copy(t);
  const git = (...told) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...told], { cwd: file('.'), stdio: 'ignore' });
  const change = (name) => writeFileSync(file(name), readFileSync(file(name), 'utf8') + '\n');
  const [screen, code] = ['clients/desktop/src/main/main.ts', 'server/crates/core/src/lib.rs'];
  const before = read();
  git('init', '-q');
  git('add', '-A');
  git('commit', '-qm', 'before');
  assert.equal(run('--stage', '8.00.00'), 'ok');
  assert.match(run('--stage', '8.00.00'), /already/);
  assert.equal(run(), 'ok', 'Nothing changed yet.');
  change(screen);
  assert.match(run(), /not raised: client\./, 'Also before the stage is committed.');
  git('commit', '-qam', 'the stage and a change of the app');
  assert.equal(run(), 'ok', 'That one began the stage.');
  change(code);
  git('commit', '-qam', 'the server');
  assert.match(run(), /not raised: server\./);
  assert.equal(run('--raise'), 'ok');
  const build = Math.max(before.client.build, before.server.build) + 1;
  assert.deepEqual(read(), { ...before, stage: '8.00.00', server: { ...before.server, version: '8.00.00', build } }, 'Its notes stay.');
  git('commit', '-qam', 'raised');
  // The numbers of the crates of the server are also in the files of the app.
  assert.equal(run(), 'ok');
  assert.equal(run('--raise'), 'ok');
  assert.equal(read().client.version, before.client.version);
  change(screen);
  change(code);
  assert.match(run(), /not raised: client\./);
  edit((release) => { release.server.version = '8.00.01'; });
  assert.match(run('--sync'), /ahead of the stage/);
});

test('code that is put into use has a build that never meant other code', (t) => {
  const { read, run, file } = copy(t);
  const git = (...told) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...told], { cwd: file('.'), stdio: 'ignore' });
  const change = (name) => writeFileSync(file(name), readFileSync(file(name), 'utf8') + '\n');
  // As if both sides were raised in this stage already, which a stage of one side is not.
  assert.equal(run('--build', 'both'), 'ok');
  const before = read();
  assert.match(run('--used', 'client'), /Needs the checkout with git/);
  git('init', '-q');
  git('add', '-A');
  git('commit', '-qm', 'before');
  assert.equal(run('--used', 'client'), 'ok');
  change('clients/desktop/src/main/main.ts');
  assert.match(run('--used', 'client'), /was other code already/, 'Also what is not committed.');
  assert.equal(run('--used', 'server'), 'ok');
  assert.equal(run(), 'ok', 'Another change of the same stage may still be merged.');
  assert.equal(run('--build', 'client'), 'ok');
  assert.deepEqual(read(), { ...before, client: { ...before.client, version: before.stage, build: Math.max(before.client.build, before.server.build) + 1 } });
  assert.match(run('--used', 'client'), /not committed yet/);
  git('commit', '-qam', 'a build of its own');
  assert.equal(run('--used', 'client'), 'ok');
  assert.equal(run('--used', 'server'), 'ok');
  // The command line of the app is made of code of the server.
  change('server/crates/cli/src/main.rs');
  git('commit', '-qam', 'the command line');
  assert.match(run('--used', 'client'), /was other code already/);
  assert.match(run('--used', 'server'), /was other code already/);
  assert.equal(run('--build', 'both'), 'ok');
  assert.equal(read().client.build, read().server.build);
});

test('what does not fit together is refused', (t) => {
  const { read, run, edit, file } = copy(t);
  const { version, schemas, sql } = read().database;
  const makes = (identity) => writeFileSync(file('server/tests/compact-library.sh'), `echo ${identity}\n`);
  makes(schemas[version]);
  assert.match(run('--database'), /The schema is still/);
  writeFileSync(file(IDENTITY), 'f'.repeat(64) + '\n');
  assert.match(run(), /The schema changed/);
  makes('f'.repeat(64));
  assert.equal(run('--database'), 'ok');
  assert.deepEqual(read().database, { version: version + 1, schemas: { ...schemas, [version + 1]: 'f'.repeat(64) }, sql });
  edit((release) => { release.database.version -= 1; });
  assert.match(run('--sync'), /database\.version/);
  edit((release) => { release.database.version += 1; release.client.contract.accepts_from = release.server.contract.number + 1; });
  assert.match(run('--sync'), /understand each other/);
  // The client may stay behind while the server speaks more.
  edit((release) => { release.server.contract.number += 1; });
  assert.equal(run('--sync'), 'ok');
  edit((release) => { release.server.build += 1; });
  assert.match(run(), /Release inputs differ/);
});

test('no change of the database goes without its version', (t) => {
  const { read, run, file } = copy(t);
  const before = read().database;
  const sql = (name) => file(`server/crates/postgres/sql/compact/${name}`);
  const add = (name, text) => { const old = readFileSync(sql(name), 'utf8'); writeFileSync(sql(name), old + text); return () => writeFileSync(sql(name), old); };
  const makes = (identity) => writeFileSync(file('server/tests/compact-library.sh'), identity ? `echo ${identity}\n` : 'exit 1\n');
  makes(before.schemas[before.version]);
  add('tables.sql', '\n-- Only a word about it.\n');
  assert.equal(run(), 'ok');
  // A right alone: the identity does not show it.
  const back = add('grants.sql', 'GRANT DELETE ON library.photos TO muselens_runtime;\n');
  assert.match(run(), /The SQL of the database changed/);
  assert.match(run('--sync'), /The SQL of the database changed/);
  assert.match(run('--database'), /Let identity\.sql show them/);
  back();
  assert.equal(run(), 'ok');
  // An index, with an identity that nobody made anew.
  add('photos.sql', 'CREATE INDEX another ON library.photos(id);\n');
  assert.match(run(), /The SQL of the database changed/);
  makes();
  assert.match(run('--database'), /Docker is needed/);
  makes('e'.repeat(64));
  assert.equal(run('--database'), 'ok');
  assert.equal(readFileSync(sql('identity.sha256'), 'utf8').trim(), 'e'.repeat(64));
  assert.equal(read().database.version, before.version + 1);
  assert.equal(run(), 'ok');
  // The same said in another way stays the same database.
  add('photos.sql', 'SELECT 1;\n');
  assert.match(run(), /The SQL of the database changed/);
  assert.equal(run('--database'), 'ok');
  assert.equal(read().database.version, before.version + 1);
  assert.equal(run(), 'ok');
});

test('the app that runs has to be the one of the checkout', { skip: process.platform === 'win32' }, (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'in-use-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const { client, server, database } = JSON.parse(readFileSync(join(root, 'release.json'), 'utf8'));
  const program = join(folder, 'muselens');
  const looks = (file, view) => {
    writeFileSync(program, `#!/bin/sh\nif [ "$1" = --version ]; then echo 'muselens client ${client.version} (build ${file}), server 0'; exit; fi\n${view ? `echo '${JSON.stringify(view)}'` : 'exit 3'}\n`);
    chmodSync(program, 0o755);
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(root, 'scripts/in-use.mjs'), program], { encoding: 'utf8', env: { ...process.env, MUSELENS_IN_USE_WAIT: '0' } });
    return status === 0 ? stdout : `failed: ${stderr}`;
  };
  const right = { version: `${client.version} 개발`, build: client.build, serverVersion: server.version, serverBuild: server.build, databaseVersion: database.version };
  assert.match(looks(client.build, right), /^.* runs, with server .* and database \d+\.\n$/);
  assert.match(looks(client.build, { ...right, serverBuild: 1 }), /This checkout has server/);
  assert.match(looks(client.build - 1, right), /failed: .*Installed is another app/s);
  assert.match(looks(client.build, { ...right, build: client.build - 1 }), /failed: .*another one than this checkout/s);
  assert.match(looks(client.build, { ...right, serverVersion: undefined }), /failed: .*has not reached its server/s);
  assert.match(looks(client.build), /failed: .*does not run/s);
});

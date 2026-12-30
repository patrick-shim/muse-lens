// Publishes from a copy of this checkout to a GitHub that is a folder: the first release after
// 0.00.14, one with only the app, one with only the server, and what has to be refused. The copy
// knows a key of its own. Its files are stand-ins, but the program that signs is the real one.
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const source = fileURLToPath(new URL('../', import.meta.url));
const place = mkdtempSync(join(tmpdir(), 'publish-'));
const [copy, github, programs] = ['copy', 'github', 'bin'].map((name) => join(place, name));
const target = process.env.CARGO_TARGET_DIR ?? join(source, 'server/target');
const git = (...words) => execFileSync('git', ['-C', copy, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'core.hooksPath=/dev/null', ...words], { encoding: 'utf8' }).trim();
/** As much of `gh` as publish.sh and put-out.sh use. A release is a folder with its files. */
const GH = `#!${process.execPath}
const fs = require('node:fs'), { basename, join } = require('node:path'), { execFileSync } = require('node:child_process');
const root = ${JSON.stringify(github)}, args = process.argv.slice(2), after = (word) => args[args.indexOf(word) + 1];
const kept = join(root, 'releases.json'), releases = JSON.parse(fs.readFileSync(kept, 'utf8'));
const missing = () => { console.error('gh: Not Found (HTTP 404)'); process.exit(1); };
const files = (r) => fs.readdirSync(join(root, r.tag_name)).map((name) => ({ name, size: fs.statSync(join(root, r.tag_name, name)).size, state: 'uploaded' }));
const seen = (r) => ({ ...r, assets: files(r) });
const tell = (value) => process.stdout.write(args.includes('--jq') ? execFileSync('jq', ['-r', after('--jq')], { input: JSON.stringify(value) }) : JSON.stringify(value));
if (args[0] === 'api') {
  const path = args.find((word) => word.startsWith('repos/')).replace(/^repos\\/[^/]+\\/[^/]+\\//, '');
  if (args.includes('PATCH')) { releases.find((r) => r.id === Number(path.split('/')[1])).draft = false; fs.writeFileSync(kept, JSON.stringify(releases)); }
  else if (path.startsWith('releases?')) tell(releases.map(seen));
  else if (path.startsWith('actions/')) tell({ workflow_runs: JSON.parse(process.env.RUNS) });
  else {
    const name = path.split('/').at(-1), r = releases.find((r) => /^\\d+$/.test(name) ? r.id === Number(name) : !r.draft && r.tag_name === name);
    r ? tell(seen(r)) : missing();
  }
} else if (args[1] === 'download') {
  const from = join(root, args[2], after('--pattern'));
  if (!fs.existsSync(from)) missing();
  fs.copyFileSync(from, join(after('--dir'), after('--pattern')));
} else if (args[1] === 'create') {
  const words = args.slice(args.indexOf('--draft') + 1);
  fs.mkdirSync(join(root, args[2]));
  for (const file of words) fs.copyFileSync(file, join(root, args[2], basename(file)));
  releases.unshift({ id: releases.length + 1, tag_name: args[2], draft: true, prerelease: false, body: fs.readFileSync(after('--notes-file'), 'utf8') });
  fs.writeFileSync(kept, JSON.stringify(releases));
} else process.exit(9);
`;

/** Another release.json in the copy, committed. */
function raise(change) {
  const file = join(copy, 'release.json');
  const release = JSON.parse(readFileSync(file, 'utf8'));
  change(release);
  release.stage = '9.00.03';
  writeFileSync(file, `${JSON.stringify(release, null, 2)}\n`);
  execFileSync(process.execPath, [join(copy, 'scripts/release.mjs'), '--sync'], { stdio: 'pipe' });
  git('commit', '--quiet', '--all', '--message', 'Raise');
  return release;
}
/** What a run of "Build a release" leaves behind for the commit of the copy. */
function made({ client, server }, contents = 'made') {
  const folder = join(place, 'built');
  rmSync(folder, { recursive: true, force: true });
  const put = (path, text, mode = 0o600) => { mkdirSync(dirname(join(folder, path)), { recursive: true }); writeFileSync(join(folder, path), text, { mode }); };
  put(`MuseLens-mac-arm64/MuseLens-${client.version}-mac-arm64.dmg`, `mac ${contents}`);
  put('Windows-Setup-abc/MuseLens-Windows-Setup.exe', `windows ${contents}`);
  put('look/bin/muselens-ops', `#!/bin/sh\necho 'muselens-ops ${server.version} (build ${server.build}, ${git('rev-parse', 'HEAD').slice(0, 12)})'\n`, 0o700);
  if (server.build > 9002) put('look/install-server.sh', `install ${server.build}`);
  mkdirSync(join(folder, 'server'));
  execFileSync('tar', ['-cf', join(folder, 'server/server.tar'), '-C', join(folder, 'look'), '.']);
  return folder;
}
function script(words, env = {}) {
  const { status, stdout, stderr } = spawnSync('bash', [join(copy, 'scripts/publish.sh'), ...words], {
    encoding: 'utf8',
    env: {
      ...process.env, PATH: `${programs}:${process.env.PATH}`, CARGO_TARGET_DIR: target, GITHUB_ACTIONS: 'true', GITHUB_REF: 'refs/heads/main',
      GITHUB_REPOSITORY: JSON.parse(readFileSync(join(copy, 'release.json'), 'utf8')).repository, GITHUB_STEP_SUMMARY: join(place, 'summary'),
      MUSELENS_UPDATE_KEY: readFileSync(join(place, 'key'), 'utf8'), ...env,
    },
  });
  return status === 0 ? `ok ${stdout}` : stdout + stderr;
}
const out = () => JSON.parse(readFileSync(join(github, 'releases.json'), 'utf8')).filter(({ draft }) => !draft).map(({ tag_name }) => tag_name);
const manifest = (tag) => JSON.parse(readFileSync(join(github, tag, 'manifest.json'), 'utf8'));
const read = (tag, file) => readFileSync(join(github, tag, file), 'utf8');
const DMG = (version) => `MuseLens-${version}-mac-arm64.dmg`;
const SETUP = 'MuseLens-Windows-Setup.exe';

before(() => {
  for (const folder of [copy, join(github, '0.00.14'), programs]) mkdirSync(folder, { recursive: true });
  for (const file of execFileSync('git', ['-C', source, 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], { encoding: 'utf8' }).split('\0')) {
    if (!file || !existsSync(join(source, file))) continue;
    mkdirSync(dirname(join(copy, file)), { recursive: true });
    copyFileSync(join(source, file), join(copy, file));
  }
  execFileSync(process.execPath, [join(copy, 'clients/desktop/tests/next.mjs'), 'key', join(place, 'pem'), join(copy, 'server/crates/release/src/signature.rs')]);
  const secret = execFileSync('openssl', ['pkey', '-in', join(place, 'pem'), '-outform', 'DER']).subarray(-32).toString('hex');
  writeFileSync(join(place, 'key'), secret, { mode: 0o600 });
  // From 0.00.52 on it refuses the old names, and the numbers here are higher.
  writeFileSync(join(copy, 'scripts/names.mjs'), '');
  git('init', '--quiet', '--initial-branch=main');
  git('add', '--all');
  git('commit', '--quiet', '--message', 'Copy');
  writeFileSync(join(programs, 'gh'), GH, { mode: 0o700 });
  // The list of 0.00.14 knows one number for both sides, and has no Windows in it.
  writeFileSync(join(github, 'releases.json'), JSON.stringify([{ id: 1, tag_name: '0.00.14', draft: false, prerelease: false }]));
  writeFileSync(join(github, '0.00.14/manifest.json'), JSON.stringify({
    format: 1, version: '0.00.14', build: 164, commit: '4'.repeat(40), notes: ['A'], asks_below: 164,
    database: 'dab8fc3d04fa43543d706ff35fec42092712c88fde77275b93ef608524df1b1e',
    packages: ['server-linux-x64 server.tar', `mac-arm64 ${DMG('0.00.14')}`].map((line) => ({ target: line.split(' ')[0], file: line.split(' ')[1], bytes: 1, sha256: '5'.repeat(64) })),
  }));
});
after(() => rmSync(place, { recursive: true, force: true }));

test('the first release after 0.00.14, then only the app, then only the server', () => {
  const both = (client, server) => raise((release) => {
    Object.assign(release.client, { version: '9.00.01', build: client, notes: ['바뀐 점'], notes_en: ['What is new'] });
    Object.assign(release.server, { version: '9.00.01', build: server, notes: ['바뀐 점'], notes_en: ['What is new'] });
  });
  // Programs of 0.00.14 compare one number.
  both(9001, 9002);
  assert.match(script(['check-build']), /needs one version and one build for both/);

  let release = both(9002, 9002);
  assert.match(script(['check-build']), /^ok/);
  assert.match(script(['publish', made(release)], { GITHUB_REF: 'refs/heads/other' }), /made from main/);
  assert.match(script(['publish', made(release)], { MUSELENS_UPDATE_KEY: '' }), /Missing: MUSELENS_UPDATE_KEY/);
  assert.match(script(['publish', made(release)], { MUSELENS_UPDATE_KEY: '6'.repeat(64) }), /^(?!ok)/);
  rmSync(join(made(release), 'Windows-Setup-abc'), { recursive: true });
  assert.match(script(['publish', join(place, 'built')]), /Missing: .*Windows-Setup/);
  assert.deepEqual(out(), ['0.00.14']);
  assert.match(script(['rehearse', made(release)]), /^ok/);
  assert.deepEqual(out(), ['0.00.14']);
  const first = script(['publish', made(release, 'first')]);
  assert.match(first, /^ok[^]*Published 9\.00\.01/);
  assert.deepEqual(readdirSync(join(github, '9.00.01')).sort(), [DMG('9.00.01'), SETUP, 'manifest.json', 'manifest.sig', 'server.tar'].sort());
  assert.deepEqual(manifest('9.00.01').packages.map(({ target: to }) => to).sort(), ['mac-arm64', 'server-linux-x64', 'windows-x64']);
  assert.match(script(['publish', made(release)]), /published already/);
  assert.match(script(['is-published']), /^ok/);

  release = raise(({ client }) => Object.assign(client, { version: '9.00.02', build: 9003, notes: ['앱만'], notes_en: ['Only the app'] }));
  assert.match(script(['publish', made(release, 'second')]), /^ok/);
  const app = 'client-9.00.02-server-9.00.01';
  assert.deepEqual(out(), [app, '9.00.01', '0.00.14']);
  assert.equal(read(app, SETUP), 'windows second');
  assert.equal(read(app, 'server.tar'), read('9.00.01', 'server.tar'));

  release = raise(({ server }) => Object.assign(server, { version: '9.00.02', build: 9004, notes: ['서버만'], notes_en: ['Only the server'] }));
  assert.match(script(['publish', made(release, 'third')]), /^ok/);
  assert.deepEqual([read('9.00.02', SETUP), read('9.00.02', DMG('9.00.02'))], ['windows second', 'mac second']);
  assert.notEqual(read('9.00.02', 'server.tar'), read(app, 'server.tar'));
  assert.equal(read('9.00.02', 'install-server.sh'), 'install 9004');
  assert.deepEqual([manifest('9.00.02').build, manifest('9.00.02').server.build], [9003, 9004]);
});

test('only a build of this commit that passed is published', () => {
  raise(({ client }) => Object.assign(client, { version: '9.00.03', build: 9005 }));
  const run = (conclusion, other = {}) => ({ id: 7, event: 'push', conclusion, head_repository: { full_name: 'a/b' }, repository: { full_name: 'a/b' }, ...other });
  const built = (...runs) => script(['built'], { RUNS: JSON.stringify(runs) });
  assert.equal(built(run('success')).trim(), 'ok run=7');
  assert.match(built(run('failure')), /ended with failure/);
  assert.match(built(), /was not built/);
  assert.match(built(run('success', { event: 'pull_request' }), run('success', { head_repository: { full_name: 'c/b' } })), /was not built/);
});

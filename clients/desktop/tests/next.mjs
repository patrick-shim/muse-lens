// The installed app of this commit changes to the version after it, as its owner does it: it
// finds the version at a server, the button is clicked, and the next one takes its place.
// Everything is the published app itself but for two things. Its engine is the same source with
// the key of this test instead of the publishing key, because only that one can sign. And the
// next version is the same app with the next build number.
// On Windows `app` is the folder of the app. Only making the next version needs Inno Setup.
//   node tests/next.mjs key <file> <signature.rs>   makes the key; an engine built then knows it
//   node tests/next.mjs make <app> <package>        makes the next version of this app
//   node tests/next.mjs <app> <engine> <file> <package>   `file` holds the key
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, createPrivateKey, generateKeyPairSync, randomUUID, sign } from 'node:crypto';
import { copyFileSync, cpSync, createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir, userInfo } from 'node:os';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connect, debugging, json, nowhere, sleep, until } from './driver.mjs';

if (process.argv[2] === 'key') {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  writeFileSync(process.argv[3], privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
  const known = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex');
  const source = readFileSync(process.argv[4], 'utf8');
  const changed = source.replace(/^( {4}&\[")[0-9a-f]{64}("\];)$/m, `$1${known}$2`);
  assert.ok(changed.includes(known), 'the publishing key was not found in the source');
  writeFileSync(process.argv[4], changed);
  process.exit();
}
const making = process.argv[2] === 'make';
const [app, engine, key, image] = making ? [process.argv[3], '', '', process.argv[4]] : process.argv.slice(2);
if (!making && !process.env.CI) throw new Error('Only for a test computer: it replaces the installed app and its data');
const windows = process.platform === 'win32';
if (!windows && process.platform !== 'darwin') throw new Error('Only for macOS and Windows');
const run = (program, ...words) => execFileSync(program, words, { encoding: 'utf8' }).trim();
const alive = (process_) => {
  try {
    return process.kill(process_, 0);
  } catch {
    return false;
  }
};
const digest = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
const work = realpathSync.native(mkdtempSync(join(tmpdir(), 'next-version-')));

const mac = {
  target: 'mac-arm64',
  file: 'next.dmg',
  data: join(homedir(), 'Library', 'Application Support', 'MuseLens'),
  program: join(app, 'Contents/MacOS', basename(app, '.app')),
  engine: join(app, 'Contents/Helpers/muselens-engine'),
  plist: (...words) => run('/usr/bin/plutil', ...words, join(app, 'Contents/Info.plist')),
  installed: () => Number(mac.plist('-extract', 'CFBundleVersion', 'raw', '-o', '-')),
  sign: (bundle) => run('/usr/bin/codesign', '--force', '--sign', '-', '--preserve-metadata=identifier,entitlements,flags', bundle),
  make(next, to) {
    const bundle = join(work, 'disk', basename(app));
    mkdirSync(join(work, 'disk'));
    run('/usr/bin/ditto', app, bundle);
    run('/usr/bin/plutil', '-replace', 'CFBundleVersion', '-string', String(next.build), join(bundle, 'Contents/Info.plist'));
    mac.sign(bundle);
    // macOS looks through the new volume meanwhile, and hdiutil then says that it is busy.
    for (let left = 4; ; left--) {
      try {
        return run('/usr/bin/hdiutil', 'create', '-ov', '-volname', 'Next', '-srcfolder', join(work, 'disk'), '-fs', 'HFS+', '-format', 'UDZO', to);
      } catch (error) {
        if (!left || !`${error.stderr}`.includes('Resource busy')) throw error;
        Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 5000);
      }
    }
  },
  folder: (path) => mkdirSync(path, { recursive: true, mode: 0o700 }),
  kept: () => {},
  owned: () => {},
  end: (process_) => process.kill(process_, 'SIGKILL'),
};
const system = (name) => join(process.env.SystemRoot, 'System32', name);
const setup = {
  target: 'windows-x64',
  file: 'next.exe',
  data: join(process.env.LOCALAPPDATA ?? '', 'MuseLens'),
  program: join(app, 'MuseLens.exe'),
  engine: join(app, 'resources', 'helpers', 'muselens-engine.exe'),
  installed: () => Number(/0x[0-9a-f]+/i.exec(run(system('reg.exe'), 'query', 'HKCU\\Software\\MuseLens', '/v', 'Build'))[0]),
  sign: () => {},
  make(next, to) {
    const scripts = fileURLToPath(new URL('../../windows/Scripts/', import.meta.url));
    const compiler = run('pwsh', '-NoProfile', '-File', join(scripts, 'Find-InnoSetup.ps1'));
    const arm = process.arch === 'arm64';
    cpSync(app, join(work, process.arch, `MuseLens-win32-${process.arch}`), { recursive: true });
    if (arm) {
      // The setup always holds a folder for x64 too, of which this computer takes nothing.
      mkdirSync(join(work, 'x64', 'MuseLens-win32-x64'), { recursive: true });
      writeFileSync(join(work, 'x64', 'MuseLens-win32-x64', 'nothing.txt'), 'nothing');
    }
    const words = { PackageRoot: work, InstallerOutput: join(work, 'setup'), WindowsBuild: next.build, ProductVersion: next.version, WindowsVersion: `9.0.0.${next.build}`, Revision: '3'.repeat(40), ProductName: 'MuseLens' };
    run(compiler, '/Qp', ...(arm ? ['/DArm64'] : []), ...Object.entries(words).map(([name, value]) => `/D${name}=${value}`), join(scripts, 'MuseLens.iss'));
    copyFileSync(join(work, 'setup', 'MuseLens-Windows-Setup.exe'), to);
  },
  // Only the engine makes folders that it takes for private ones.
  folder: (path) => run(published, 'host-storage', 'create-dir', path),
  // The engine reads a key only as Windows keeps it for this user. windows.rs of the engine has the same words.
  kept: (path) => run(system('WindowsPowerShell\\v1.0\\powershell.exe'), '-NoProfile', '-NonInteractive', '-Command', [
    "$ErrorActionPreference = 'Stop'",
    "[void][Reflection.Assembly]::LoadWithPartialName('System.Security')",
    `$path = '${path.replaceAll("'", "''")}'`,
    "$words = [Text.Encoding]::UTF8.GetBytes('MuseLens.Windows.Chromium.enrollment.v1')",
    "[IO.File]::WriteAllBytes($path, [Security.Cryptography.ProtectedData]::Protect([IO.File]::ReadAllBytes($path), $words, 'CurrentUser'))",
  ].join('; ')),
  // What an administrator makes belongs to all of them.
  owned: (path) => run(system('icacls.exe'), path, '/setowner', userInfo().username),
  end(process_) {
    assert.ok(alive(process_), 'the app ended by itself');
    try {
      run(system('taskkill.exe'), '/PID', String(process_), '/T', '/F');
    } catch (error) {
      // One of its children ended by itself in the same moment. Only the app itself counts.
      if (alive(process_)) throw error;
    }
  },
};
const here = windows ? setup : mac;
const release = JSON.parse(readFileSync(new URL('../../../release.json', import.meta.url), 'utf8'));
const next = { build: release.client.build + 1, version: '9.00.00' };
if (making) {
  here.make(next, image);
  rmSync(work, { recursive: true, force: true });
  process.exit();
}
const present = here.installed();
assert.equal(present, release.client.build);
const published = join(work, windows ? 'published-engine.exe' : 'published-engine');
copyFileSync(here.engine, published);
const engineOfNext = digest(here.engine);
const manifest = JSON.stringify({
  format: 1, ...next, commit: '3'.repeat(40), notes: ['한 번 더 바뀝니다'], database: '4'.repeat(64),
  // Only the click installs it, however long nobody touched this computer. For the other way: starting.mjs.
  asks_below: next.build,
  packages: [{ target: here.target, file: here.file, bytes: statSync(image).size, sha256: digest(image) }],
});
const signature = sign(null, Buffer.concat([Buffer.from('muselens release manifest 1\0'), Buffer.from(manifest)]), createPrivateKey(readFileSync(key))).toString('hex');

// As much of a server as the look for updates needs. Whatever else the app asks is not there.
const server = createServer((request, answer) => {
  if (request.url === '/api/v1/updates') {
    answer.setHeader('Content-Type', 'application/json');
    answer.end(JSON.stringify({ make_way: false, offered: { build: next.build, manifest, signature } }));
  } else if (request.url === `/api/v1/updates/${next.build}/${here.file}` && !request.headers.range) {
    answer.setHeader('Content-Length', statSync(image).size);
    createReadStream(image).pipe(answer);
  } else answer.writeHead(404).end();
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));

const { data } = here;
const updates = `${data}-updates`;
const client = join(data, 'data', 'client');
for (const folder of [data, updates]) rmSync(folder, { recursive: true, force: true });
for (const folder of [data, join(data, 'data'), client]) here.folder(folder);
const agent = randomUUID();
const connection = {
  'agent.token': `iga1.${agent}.${'t'.repeat(43)}`,
  'bootstrap.toml': `bootstrap_version = 1\n\n[control_plane]\napi_url = "http://127.0.0.1:${server.address().port}"\nagent_id = "${agent}"\ntoken_file = "agent.token"\n`,
};
for (const [name, text] of Object.entries(connection)) {
  writeFileSync(join(client, name), text, { mode: 0o600 });
  if (name === 'agent.token') here.kept(join(client, name));
  here.owned(join(client, name));
}

copyFileSync(engine, here.engine);
here.sign(app);
assert.notEqual(digest(here.engine), engineOfNext);

const child = spawn(here.program, [debugging, nowhere], { stdio: ['ignore', 'inherit', 'inherit'] });
const ended = new Promise((done) => child.once('exit', done));
const note = (name) => join(updates, name);
let running;
// The login of Instagram, for which one invented cookie stands. The app is not told to keep it at once.
const LOGIN = { name: 'muselens_test', value: 'kept' };
const instagram = async () => connect((await until('the Instagram view', async () => {
  const pages = (await json('list')).filter(({ type }) => type === 'page');
  return pages.some(({ url }) => url.startsWith('app:')) && pages.find(({ url }) => !/^(app|file):/.test(url));
})).webSocketDebuggerUrl);
try {
  await until('the app', () => json('version'));
  const screen = await connect((await until('the window', async () => (await json('list')).find(({ type, url }) => type === 'page' && url.startsWith('app:')))).webSocketDebuggerUrl);
  const evaluate = async (expression) => (await screen.ask('Runtime.evaluate', { expression, returnByValue: true })).result.value;
  const click = (text) => until(`the button ${text}`, () => evaluate(`(() => { const b = [...document.querySelectorAll('button')].find((b) => b.checkVisibility() && b.textContent.trim().startsWith('${text}')); b?.click(); return !!b; })()`));
  const signingIn = await instagram();
  const taken = await signingIn.ask('Network.setCookie', { ...LOGIN, url: 'https://www.instagram.com/', secure: true, httpOnly: true, expires: Date.now() / 1000 + 86_400 });
  assert.equal(taken.success, true);
  signingIn.close();
  await click('설정');
  // The app looks for the first time a minute after its start.
  await until('the offer', () => evaluate(`document.body.innerText.includes('${next.version} 버전이 나왔습니다')`), 150);
  assert.equal(existsSync(note('trial.json')), false);
  await click('버전과 업데이트');
  await click('지금 바꾸기');
  assert.equal(await Promise.race([ended.then(() => 'ended'), sleep(60_000)]), 'ended', 'the app did not make way for the update');
  running = await until('the next version', async () => Number(readFileSync(note('running'), 'utf8')), 300);
  assert.equal(here.installed(), next.build);
  // Its own engine came with it.
  if (windows) assert.equal(digest(here.engine), engineOfNext);
  // No real server is here to answer it. See update_installed.rs for the way back.
  await sleep(5000);
  writeFileSync(note('works'), String(next.build));
  const last = await until('the end of the update', async () => !existsSync(note('trial.json')) && JSON.parse(readFileSync(note('last.json'), 'utf8')), 60);
  assert.deepEqual([last.build, last.problem], [next.build, null]);
  assert.equal(here.installed(), next.build);
  const told = readFileSync(join(data, 'Operations/logs/app.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);
  const errors = told.filter(({ code }) => code === 'error').map(({ message }) => message);
  console.log('errors the app kept:', errors);
  assert.equal(errors.some((message) => /is not a function|undefined|look for updates failed/.test(message)), false);
  // The next version was started by the updater and cannot be asked, so it starts once more.
  here.end(running);
  running = undefined;
  await sleep(5000);
  const again = spawn(here.program, [debugging, nowhere], { stdio: ['ignore', 'inherit', 'inherit'] });
  try {
    await until('the next version again', () => json('version'));
    const view = await instagram();
    const { cookies } = await view.ask('Network.getCookies', { urls: ['https://www.instagram.com/'] });
    view.close();
    assert.equal(cookies.find(({ name }) => name === LOGIN.name)?.value, LOGIN.value, 'the update lost the login of Instagram');
  } finally {
    here.end(again.pid);
  }
  console.log(`next: ${present} became ${next.build}, login kept`);
} catch (error) {
  for (const file of [note('update.log'), note('last.json'), join(data, 'Operations/logs/app.jsonl')]) if (existsSync(file)) console.log(file, readFileSync(file, 'utf8').slice(-4000));
  throw error;
} finally {
  server.close();
  if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  if (running) try { here.end(running); } catch { /* It ended by itself. */ }
}
process.exit();

// The installed app of this commit changes to the version after it, as its owner does it: it
// finds the version at a server, the button is clicked, and the next one takes its place.
// Everything is the published app itself but for two things. Its engine is the same source with
// the key of this test instead of the publishing key, because only that one can sign. And the
// next version is the same app with the next build number.
//   node tests/next.mjs key <file>               makes the key, prints the public half
//   node tests/next.mjs <app> <engine> <file>    `file` holds the key, the engine knows it
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, createPrivateKey, generateKeyPairSync, randomUUID, sign } from 'node:crypto';
import { copyFileSync, createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { connect, debugging, json, nowhere, sleep, until } from './driver.mjs';

if (process.argv[2] === 'key') {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  writeFileSync(process.argv[3], privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
  console.log(Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex'));
  process.exit();
}
const [app, engine, key] = process.argv.slice(2);
if (!process.env.CI) throw new Error('Only for a test computer: it replaces the installed app and its data');
if (process.platform !== 'darwin') throw new Error('Only for macOS');
const run = (program, ...rest) => execFileSync(program, rest, { encoding: 'utf8' }).trim();
const plist = (bundle, name) => run('/usr/bin/plutil', '-extract', name, 'raw', '-o', '-', join(bundle, 'Contents/Info.plist'));
const present = Number(plist(app, 'CFBundleVersion'));
const next = { build: present + 1, version: '9.00.00' };

const work = mkdtempSync(join(tmpdir(), 'next-version-'));
mkdirSync(join(work, 'disk'));
const bundle = join(work, 'disk', basename(app));
run('/usr/bin/ditto', app, bundle);
run('/usr/bin/plutil', '-replace', 'CFBundleVersion', '-string', String(next.build), join(bundle, 'Contents/Info.plist'));
run('/usr/bin/codesign', '--force', '--sign', '-', '--preserve-metadata=identifier,entitlements,flags', bundle);
const image = join(work, 'next.dmg');
run('/usr/bin/hdiutil', 'create', '-volname', 'Next', '-srcfolder', join(work, 'disk'), '-fs', 'HFS+', '-format', 'UDZO', image);
const manifest = JSON.stringify({
  format: 1, ...next, commit: '3'.repeat(40), notes: ['한 번 더 바뀝니다'], database: '4'.repeat(64),
  // Only the click installs it, however long nobody touched this computer. For the other way: starting.mjs.
  asks_below: next.build,
  packages: [{ target: 'mac-arm64', file: 'next.dmg', bytes: statSync(image).size, sha256: createHash('sha256').update(readFileSync(image)).digest('hex') }],
});
const signature = sign(null, Buffer.concat([Buffer.from('muselens release manifest 1\0'), Buffer.from(manifest)]), createPrivateKey(readFileSync(key))).toString('hex');

// As much of a server as the look for updates needs. Whatever else the app asks is not there.
const server = createServer((request, answer) => {
  if (request.url === '/api/v1/updates') {
    answer.setHeader('Content-Type', 'application/json');
    answer.end(JSON.stringify({ make_way: false, offered: { build: next.build, manifest, signature } }));
  } else if (request.url === `/api/v1/updates/${next.build}/next.dmg` && !request.headers.range) {
    answer.setHeader('Content-Length', statSync(image).size);
    createReadStream(image).pipe(answer);
  } else answer.writeHead(404).end();
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));

const support = join(homedir(), 'Library', 'Application Support');
const data = join(support, 'MuseLens');
const updates = `${data}-updates`;
const client = join(data, 'data', 'client');
for (const folder of [data, updates]) rmSync(folder, { recursive: true, force: true });
mkdirSync(client, { recursive: true, mode: 0o700 });
const agent = randomUUID();
writeFileSync(join(client, 'agent.token'), `iga1.${agent}.${'t'.repeat(43)}`, { mode: 0o600 });
writeFileSync(join(client, 'bootstrap.toml'), `bootstrap_version = 1\n\n[control_plane]\napi_url = "http://127.0.0.1:${server.address().port}"\nagent_id = "${agent}"\ntoken_file = "${join(client, 'agent.token')}"\n`, { mode: 0o600 });

const helper = join(app, 'Contents/Helpers/muselens-engine');
renameSync(helper, join(work, 'published-engine'));
copyFileSync(engine, helper);
run('/usr/bin/codesign', '--force', '--sign', '-', '--preserve-metadata=identifier,entitlements,flags', app);

const child = spawn(join(app, 'Contents/MacOS', basename(app, '.app')), [debugging, nowhere], { stdio: ['ignore', 'inherit', 'inherit'] });
const ended = new Promise((done) => child.once('exit', done));
const note = (name) => join(updates, name);
let running;
try {
  await until('the app', () => json('version'));
  const screen = await connect((await until('the window', async () => (await json('list')).find(({ type, url }) => type === 'page' && url.startsWith('app:')))).webSocketDebuggerUrl);
  const evaluate = async (expression) => (await screen.ask('Runtime.evaluate', { expression, returnByValue: true })).result.value;
  const click = (text) => until(`the button ${text}`, () => evaluate(`(() => { const b = [...document.querySelectorAll('button')].find((b) => b.checkVisibility() && b.textContent.trim().startsWith('${text}')); b?.click(); return !!b; })()`));
  await click('설정');
  // The app looks for the first time a minute after its start.
  await until('the offer', () => evaluate(`document.body.innerText.includes('${next.version} 버전이 나왔습니다')`), 150);
  assert.equal(existsSync(note('trial.json')), false);
  await click('버전과 업데이트');
  await click('지금 바꾸기');
  assert.notEqual(await Promise.race([ended.then(() => 'ended'), sleep(60_000)]), undefined, 'the app did not make way for the update');
  running = await until('the next version', async () => Number(readFileSync(note('running'), 'utf8')), 120);
  assert.equal(plist(app, 'CFBundleVersion'), String(next.build));
  // No real server is here to answer it. See update_installed.rs for the way back.
  await sleep(5000);
  writeFileSync(note('works'), String(next.build));
  const last = await until('the end of the update', async () => !existsSync(note('trial.json')) && JSON.parse(readFileSync(note('last.json'), 'utf8')), 60);
  assert.deepEqual([last.build, last.problem], [next.build, null]);
  assert.equal(plist(app, 'CFBundleVersion'), String(next.build));
  const told = readFileSync(join(data, 'Operations/logs/app.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);
  const errors = told.filter(({ code }) => code === 'error').map(({ message }) => message);
  console.log('errors the app kept:', errors);
  assert.equal(errors.some((message) => /is not a function|undefined|look for updates failed/.test(message)), false);
  console.log(`next: ${present} became ${next.build}`);
} catch (error) {
  for (const file of [note('update.log'), note('last.json'), join(data, 'Operations/logs/app.jsonl')]) if (existsSync(file)) console.log(file, readFileSync(file, 'utf8').slice(-4000));
  throw error;
} finally {
  server.close();
  if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  if (running) try { process.kill(running); } catch { /* It ended by itself. */ }
}
process.exit();

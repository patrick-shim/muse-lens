// Uses the built app only through `muselens`, on a desktop or under xvfb, as somebody would who
// never sees its window. `node tests/command-line.mjs <muselens>`. In an
// empty folder nothing is connected or collected.
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { dataFolder } from './fixtures/data-folder.mjs';

const program = resolve(process.argv[2]);
const root = fileURLToPath(new URL('..', import.meta.url));
const electron = createRequire(import.meta.url)('electron');
const { around, data, remove } = await dataFolder();
const env = {
  ...process.env,
  MUSELENS_APP_DATA: data,
  MUSELENS_DATA: data,
  MUSELENS_HELPERS: process.env.MUSELENS_HELPERS ?? join(around, 'no-helpers'),
  MUSELENS_RESOURCES: join(root, '..', process.platform === 'win32' ? 'windows' : 'mac', 'Resources'),
};
/** Runs a command, which has to end with `exit`, and gives its answers. */
const muselens = (exit, ...words) =>
  new Promise((done, failed) =>
    execFile(program, ['app', '--json', ...words], { env, timeout: 90_000, maxBuffer: 1 << 26 }, (error, output) => {
      const answers = output.split('\n').filter(Boolean).map((line) => JSON.parse(line));
      const code = error ? error.code : 0;
      if (code === exit) done(answers);
      else failed(new Error(`${words.join(' ')} ended with ${code} instead of ${exit}: ${output}`));
    }),
  );
const status = async () => (await muselens(0, 'status'))[0];
/** A port that nobody listens on. */
const free = () =>
  new Promise((done) => {
    const server = createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });
/** Makes the app stand still and go on. Windows has no signal for it, and there it has to be the Electron of this test. */
const natives = { SIGSTOP: 'NtSuspendProcess', SIGCONT: 'NtResumeProcess' };
function signal(pid, name) {
  if (process.platform !== 'win32') return process.kill(pid, name);
  const script = `$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$app = Get-Process -Id ${pid}
if ($app.Path -ne '${electron.replaceAll("'", "''")}') { throw 'Another program' }
Add-Type -Namespace Test -Name Native -MemberDefinition '[DllImport("ntdll.dll")] public static extern int ${natives[name]}(System.IntPtr process);'
if ([Test.Native]::${natives[name]}($app.Handle) -ne 0) { throw 'Refused' }`;
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(script, 'utf16le').toString('base64')]);
}
/** Ends the process of the app's own screens, as a crash does. */
async function endScreens(port) {
  const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const { webSocketDebuggerUrl } = pages.find(({ type, url }) => type === 'page' && url.startsWith('app://'));
  const socket = new WebSocket(webSocketDebuggerUrl);
  await new Promise((done, failed) => {
    socket.onopen = done;
    socket.onerror = failed;
  });
  socket.send(JSON.stringify({ id: 1, method: 'Page.crash' }));
  return () => socket.close();
}
let started;
const linux = process.platform === 'linux' ? ['--no-sandbox'] : [];

try {
  assert.equal((await muselens(3, 'status'))[0].error.code, 'not_reachable');
  const port = await free();
  assert.equal((await muselens(0, 'start', '--program', electron, '--', ...linux, `--remote-debugging-port=${port}`, root))[0].started, true);
  assert.equal((await muselens(0, 'start'))[0].started, false);

  const running = () => JSON.parse(readFileSync(join(data, 'Operations', 'Control', 'control.json'), 'utf8')).pid;
  started = running();
  {
    // It stands still for longer than Chromium waits, and is neither ended nor asked to show itself.
    const again = (...words) => new Promise((done) => spawn(electron, [...linux, root, ...words], { env, stdio: 'ignore' }).once('exit', done));
    signal(started, 'SIGSTOP');
    try {
      const began = Date.now();
      assert.equal(await again('--hidden'), 1);
      assert.ok(Date.now() - began < 20_000);
    } finally {
      signal(started, 'SIGCONT');
    }
    assert.equal((await muselens(0, 'start'))[0].started, false);
    assert.equal(await again('--hidden'), 0);
    assert.equal(running(), started);
  }
  const view = await status();
  assert.equal(view.engine.connection, 'needs_code');
  assert.equal(view.run.state, 'idle');
  // The same words as in the card behind the version.
  const release = JSON.parse(readFileSync(new URL('../../../release.json', import.meta.url), 'utf8'));
  const [shown] = await muselens(0, 'update', 'show');
  assert.deepEqual([shown.version, shown.build, shown.notes], [release.version, release.build, release.notes]);
  // Nothing of the installed app is seen here.
  assert.equal(view.run.profile ?? '', '');
  assert.equal((await muselens(1, 'profiles', 'list'))[0].error.code, 'app_not_connected');
  assert.equal((await muselens(1, 'collect'))[0].error.code, 'refused');
  assert.equal((await muselens(1, 'retry'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(4, 'switch-account'))[0].error.code, 'confirmation_needed');
  await muselens(0, 'wait', '--timeout', '5');

  const watcher = spawn(program, ['app', '--json', 'status', '--watch'], { env });
  let watched = '';
  watcher.stdout.on('data', (more) => (watched += more));
  await new Promise((done) => watcher.stdout.once('data', done));
  await muselens(0, 'theme', 'dark');
  assert.equal((await status()).settings.theme, 'dark');
  assert.equal((await muselens(1, 'pause'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(1, 'stop'))[0].error.code, 'nothing_to_do');
  await muselens(0, 'auto-resume', 'on');
  await muselens(0, 'notify', 'off');
  await muselens(0, 'ticker', 'off');
  assert.deepEqual((await status()).settings, { theme: 'dark', autoResume: true, notify: false, ticker: false });
  const [{ reading }] = await muselens(0, 'machine');
  assert.ok(reading.cpu >= 0 && reading.cpu <= 1 && reading.memory.total > 0, 'measured by the engine');
  await muselens(0, 'auto-resume', 'off');
  assert.equal((await muselens(1, 'photo-choice', 'person'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(1, 'speed'))[0].error.code, 'not_known');
  assert.equal((await muselens(1, 'speed', 'fast'))[0].error.code, 'nothing_to_do');
  for (const words of [['limit', '20'], ['save', '1', '--address', 'http://127.0.0.1:9', '--model', 'demo'], ['remove', '1'], ['choice', 'own']])
    assert.equal((await muselens(1, 'captions', ...words))[0].error.code, 'not_connected', words[0]);
  await muselens(0, 'open', 'captions');
  await muselens(0, 'open', 'settings');

  // The screens end, and only they come back. The fourth time within minutes they wait for the owner.
  const told = async (code) => (await muselens(0, 'logs', '--source', 'app', '--last', '1000')).filter(({ fields }) => fields.code === code).length;
  const until = async (code, times) => {
    for (let i = 0; i < 60; i++) {
      if ((await told(code)) === times) return;
      await new Promise((done) => setTimeout(done, 250));
    }
    assert.fail(`${code} was not told ${times} times`);
  };
  for (const times of [1, 2, 3, 4]) {
    const close = await endScreens(port);
    await until('screen_ended', times);
    close();
    if (times < 4) await until('screen_back', times);
  }
  assert.match((await status()).said, /화면에 문제가 생겨 다시 열었습니다/);
  await new Promise((done) => setTimeout(done, 1_000));
  assert.equal(await told('screen_back'), 3);
  await until('notified', 1);
  await muselens(0, 'open');
  await until('screen_back', 4);
  await muselens(0, 'quit');
  await muselens(3, 'status');
  started = undefined;
  assert.ok(watched.trim().split('\n').length >= 2, 'watching tells the changes');

  // What happened can be read when the app is gone.
  const logs = await muselens(0, 'logs', '--source', 'app', '--last', '1000');
  const codes = logs.map((line) => line.fields.code);
  assert.equal(codes.at(-1), 'app_ended');
  for (const code of ['app_started', 'request', 'run_changed']) assert.ok(codes.includes(code), code);
  assert.ok(logs.some(({ fields }) => fields.source === 'cli' && fields.request === 'theme' && fields.theme === 'dark'));
  console.log(`command line: ok, ${logs.length} lines of log`);
} finally {
  await muselens(0, 'quit').catch(() => {
    // It does not answer any more. Nothing else is ended than the app that this test started.
    // One that ended already must not hide why the test failed.
    try {
      if (started) process.kill(started, 'SIGKILL');
    } catch (error) {
      if (error.code !== 'ESRCH') throw error;
    }
  });
  await remove();
}

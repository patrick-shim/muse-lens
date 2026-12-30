// Uses the built app only through `muselens`, on a desktop or under xvfb, as somebody would who
// never sees its window. `node tests/command-line.mjs <muselens>`. In an
// empty folder nothing is connected or collected.
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { dataFolder } from './fixtures/data-folder.mjs';
import { electron, quiet } from './fixtures/electron.mjs';

const program = resolve(process.argv[2]);
const root = fileURLToPath(new URL('..', import.meta.url));
const { around, data, remove } = await dataFolder();
const env = {
  ...process.env,
  MUSELENS_APP_DATA: data,
  MUSELENS_DATA: data,
  MUSELENS_HELPERS: process.env.MUSELENS_HELPERS ?? join(around, 'no-helpers'),
  MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources'),
  // This copy is not installed. So it reads how updates ended like one that is.
  MUSELENS_UPDATES: '500',
};
// As the engine leaves it when a new version did not work.
mkdirSync(`${data}-updates`, { mode: 0o700 });
writeFileSync(join(`${data}-updates`, 'last.json'), JSON.stringify({ build: 99_999, version: '0.00.99', problem: 'no_server', at: '2027-01-01T00:00:00Z', failures: 1 }));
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
  assert.equal((await muselens(0, 'start', '--program', electron, '--', ...quiet, ...linux, `--remote-debugging-port=${port}`, root))[0].started, true);
  assert.equal((await muselens(0, 'start'))[0].started, false);

  // The report of the running app. The button makes the same one with the command of its helpers.
  const [{ checks, file }] = await muselens(0, 'report');
  assert.equal(checks.find(({ name }) => name === '앱').well, true);
  const { token } = JSON.parse(readFileSync(join(data, 'Operations', 'Control', 'control.json'), 'utf8'));
  const report = readFileSync(file, 'utf8');
  assert.ok(report.includes('app_started') && !report.includes(token));

  const running = () => JSON.parse(readFileSync(join(data, 'Operations', 'Control', 'control.json'), 'utf8')).pid;
  started = running();
  {
    // It stands still for longer than Chromium waits, and is neither ended nor asked to show itself.
    const again = (...words) => new Promise((done) => spawn(electron, [...quiet, ...linux, root, ...words], { env, stdio: 'ignore' }).once('exit', done));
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
  const release = JSON.parse(readFileSync(new URL('../../../release.json', import.meta.url), 'utf8')).client;
  const [shown] = await muselens(0, 'update', 'show');
  assert.deepEqual([shown.version, shown.build, shown.notes], [release.version, release.build, release.notes]);
  assert.deepEqual(shown.updates.map(({ worked, at, title }) => [worked, at, title]), [[false, Date.parse('2027-01-01T00:00:00Z'), '0.00.99 버전에서 앞 버전으로 돌아왔습니다']]);
  // Without a server nobody can be asked.
  for (const word of ['look', 'install']) assert.equal((await muselens(1, 'update', word))[0].error.code, 'nothing_to_do', word);
  // Nothing of the installed app is seen here.
  assert.equal(view.run.profile ?? '', '');
  assert.equal((await muselens(1, 'profiles', 'list'))[0].error.code, 'app_not_connected');
  assert.equal((await muselens(1, 'collect'))[0].error.code, 'not_connected');
  assert.equal((await muselens(1, 'retry'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(4, 'switch-account'))[0].error.code, 'confirmation_needed');
  await muselens(0, 'wait', '--timeout', '5');

  const watcher = spawn(program, ['app', '--json', 'status', '--watch'], { env });
  let watched = '';
  watcher.stdout.on('data', (more) => (watched += more));
  await new Promise((done) => watcher.stdout.once('data', done));
  await muselens(0, 'theme', 'dark');
  await muselens(0, 'language', 'en');
  assert.equal((await status()).settings.language, 'en');
  await muselens(0, 'language', 'ko');
  assert.equal((await status()).settings.theme, 'dark');
  assert.equal((await muselens(1, 'pause'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(1, 'stop'))[0].error.code, 'nothing_to_do');
  await muselens(0, 'auto-resume', 'on');
  await muselens(0, 'notify', 'off');
  await muselens(0, 'ticker', 'off');
  await muselens(0, 'auto-minimize', '3');
  await muselens(0, 'detailed-tracing', 'on');
  assert.deepEqual((await status()).settings, { theme: 'dark', language: 'ko', autoResume: true, notify: false, ticker: false, startMinimized: true, autoMinimize: 3, detailedTracing: true });
  const [{ reading }] = await muselens(0, 'machine');
  assert.ok(reading.cpu >= 0 && reading.cpu <= 1 && reading.memory.total > 0, 'measured by the engine');
  await muselens(0, 'auto-resume', 'off');
  assert.equal((await muselens(1, 'photo-choice', 'person'))[0].error.code, 'nothing_to_do');
  assert.equal((await muselens(1, 'speed'))[0].error.code, 'not_known');
  assert.equal((await muselens(1, 'speed', 'fast'))[0].error.code, 'nothing_to_do');
  // Nobody opened the page for captions, so the app looks now. It names what is missing here.
  assert.match((await muselens(0, 'captions', 'show'))[0].setup.state, /^captions_no_(ollama|model|server)$/);
  for (const words of [['limit', '20'], ['save', '1', '--address', 'http://127.0.0.1:9', '--model', 'demo'], ['remove', '1'], ['choice', 'own']])
    assert.equal((await muselens(1, 'captions', ...words))[0].error.code, 'not_connected', words[0]);
  // It started without its window. What brings that up here also puts it away, whatever fails.
  const isOpen = async () => (await muselens(0, 'window'))[0].window.open;
  assert.equal(await isOpen(), false);
  try {
    await muselens(0, 'window', 'open');
    // The window manager brings it up in its own time, which on a busy computer is after the answer.
    let window;
    for (let i = 0; i < 20 && !window?.open; i++) [{ window }] = await muselens(0, 'window');
    assert.ok(window.open && window.seconds_left > 150 && window.seconds_left <= 180, JSON.stringify(window));
    assert.deepEqual(window.server_screen, { open: false });
    await muselens(0, 'open', 'captions');
  } finally {
    await muselens(0, 'window', 'minimize');
  }
  assert.equal(await isOpen(), false);

  // The screens end, and only they come back. The fourth time within minutes they wait for the owner.
  const told = async (code, title = '') => (await muselens(0, 'logs', '--source', 'app', '--last', '1000')).filter(({ fields }) => fields.code === code && (fields.title ?? '').includes(title)).length;
  const until = async (code, times, title) => {
    for (let i = 0; i < 60; i++) {
      if ((await told(code, title)) === times) return;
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
  await until('notified', 1, '화면이 자꾸 꺼집니다');
  await muselens(0, 'open');
  await until('screen_back', 4).finally(() => muselens(0, 'window', 'minimize'));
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

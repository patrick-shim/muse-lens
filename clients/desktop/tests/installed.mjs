// Checks an installed app as a person meets it: it starts, shows its version, keeps the
// Instagram login over a restart, and ends cleanly. Nothing is connected and nothing opens
// Instagram; the login is one invented cookie. The computer never had the app before.
//   node tests/installed.mjs <executable>
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';
import { connect, debugging, json, nowhere, sleep, until } from './driver.mjs';

const executable = resolve(process.argv[2]);
const windows = process.platform === 'win32';
if (!process.env.CI) throw new Error('Only for a test computer: it uses the real data folder of this account');
const data = join(windows ? process.env.LOCALAPPDATA : join(homedir(), 'Library', 'Application Support'), 'MuseLens');
const version = JSON.parse(readFileSync(fileURLToPath(new URL('../package.json', import.meta.url)), 'utf8')).version;
const label = JSON.parse(readFileSync(fileURLToPath(new URL('../../../release.json', import.meta.url)), 'utf8')).client.version;
async function start(check) {
  const child = spawn(executable, [debugging, nowhere], { stdio: ['ignore', 'inherit', 'inherit'] });
  const ended = new Promise((done) => child.once('exit', (code, signal) => done({ code, signal })));
  try {
    const browser = await connect((await until('the app', () => json('version'))).webSocketDebuggerUrl);
    // The Instagram view has its own session. It is the page that is not a screen of the app.
    // The window has no address either until its screen is loaded, so that has to come first.
    const page = (own) => async () => {
      const pages = (await json('list')).filter((t) => t.type === 'page');
      const screen = pages.find((t) => /^(app|file):/.test(t.url));
      return screen && (own ? screen : pages.find((t) => t !== screen));
    };
    await check({
      screen: async () => connect((await until('the window', page(true))).webSocketDebuggerUrl),
      instagram: async () => connect((await until('the Instagram view', page(false))).webSocketDebuggerUrl),
    });
    await browser.ask('Browser.close').catch(() => {});
    browser.close();
    const end = await Promise.race([ended, sleep(30_000)]);
    assert.ok(end, 'the app did not end when asked');
    console.log('ended', end);
  } catch (error) {
    console.log(await json('list').catch(() => 'no list'));
    throw error;
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  }
}
const cookies = (view) => view.ask('Network.getCookies', { urls: ['https://www.instagram.com/'] });
const signIn = async (app) => {
  const view = await app.instagram();
  const { success } = await view.ask('Network.setCookie', {
    name: 'muselens_test', value: 'kept', url: 'https://www.instagram.com/', secure: true, httpOnly: true,
    expires: Date.now() / 1000 + 86_400,
  });
  assert.equal(success, true);
  assert.ok((await cookies(view)).cookies.some((c) => c.name === 'muselens_test'), 'the login was not taken');
  view.close();
  await sleep(3000);
};
const signedIn = async (app) => {
  const view = await app.instagram();
  const found = (await cookies(view)).cookies.find((c) => c.name === 'muselens_test');
  assert.equal(found?.value, 'kept', 'the Instagram login of before is gone');
  view.close();
  console.log('installed: login kept');
};
const shows = (screen, text) => async () =>
  (await screen.ask('Runtime.evaluate', { expression: `document.body.innerText.includes(${JSON.stringify(text)})`, returnByValue: true })).result.value;
const screens = async (app) => {
  const screen = await app.screen();
  await until('the first screen', async () =>
    (await screen.ask('Runtime.evaluate', { expression: `!!document.querySelector(${JSON.stringify(FIRST_STEPS)})`, returnByValue: true })).result.value);
  await screen.ask('Runtime.evaluate', {
    expression: `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === '설정').click()`,
  });
  await until(`version ${label}`, shows(screen, label));
  screen.close();
  console.log(`installed: version ${label}`);
};

// What Windows starts at a sign-in. It is lost when the app is removed, while its data stays.
const RUN = ['HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', '/v', 'kr.co.neostation.MuseLens'];
const startsWithComputer = () => {
  if (!windows) return;
  const entry = execFileSync('reg', ['query', ...RUN], { encoding: 'utf8' });
  assert.ok(entry.toLowerCase().includes(executable.toLowerCase()) && entry.includes('--hidden'), entry);
  console.log('installed: starts with the computer');
};

const kept = `${data}-before-${version}`;
assert.deepEqual([data, kept].filter((path) => existsSync(path)), [], 'the app was here before');
await start(async (app) => {
  await screens(app);
  await signIn(app);
});
assert.equal(existsSync(kept), true, 'no copy of the data of before');
startsWithComputer();
if (windows) execFileSync('reg', ['delete', ...RUN, '/f']);
// Started again, as after a restart of the computer.
await start(async (app) => {
  await signedIn(app);
  await screens(app);
});
startsWithComputer();
if (windows) {
  const left = execFileSync('tasklist', { encoding: 'utf8' }).match(/^(MuseLens|muselens-)\S*/gim);
  assert.equal(left, null, `still running: ${left}`);
}
console.log('installed: ok');

// Checks an installed app as a person meets it: it starts, shows its version, keeps the
// Instagram login over a restart and an update, and ends cleanly. Nothing is connected and
// nothing opens Instagram; the login is one invented cookie.
//   node tests/installed.mjs <executable> [--signed-in] [--old]
// --signed-in expects the login of the check before. Every check leaves one behind.
// --old is the app before this one, whose screen is not read.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';
import { connect, debugging, json, nowhere, sleep, until } from './driver.mjs';

const flags = process.argv.slice(3);
const executable = resolve(process.argv[2]);
const old = flags.includes('--old');
const windows = process.platform === 'win32';
if (!process.env.CI) throw new Error('Only for a test computer: it uses the real data folder of this account');
const [data, former] = windows
  ? [join(process.env.LOCALAPPDATA, 'MuseLens'), join(process.env.LOCALAPPDATA, 'Neostation', 'Scrapper.Chromium')]
  : ['MuseLens', 'InstagramScrapper'].map((name) => join(homedir(), 'Library', 'Application Support', name));
const version = JSON.parse(readFileSync(fileURLToPath(new URL('../package.json', import.meta.url)), 'utf8')).version;
const label = JSON.parse(readFileSync(fileURLToPath(new URL('../../../release.json', import.meta.url)), 'utf8')).client.version;
async function start(check) {
  // Never --show: the old Windows app then opens Instagram by itself.
  const child = spawn(executable, [debugging, nowhere], { stdio: ['ignore', 'inherit', 'inherit'] });
  const ended = new Promise((done) => child.once('exit', (code, signal) => done({ code, signal })));
  try {
    const browser = await connect((await until('the app', () => json('version'))).webSocketDebuggerUrl);
    // The Instagram view has its own session. It is the page that is not a screen of the app.
    // The window has no address either until its screen is loaded, so that has to come first.
    const page = (own) => async () => {
      const pages = (await json('list')).filter((t) => t.type === 'page');
      const screen = pages.find((t) => /^(app|scrapper|file):/.test(t.url));
      return screen && (own ? screen : pages.find((t) => t !== screen));
    };
    await check({
      screen: async () => connect((await until('the window', page(true))).webSocketDebuggerUrl),
      instagram: async () => connect((await until('the Instagram view', page(false))).webSocketDebuggerUrl),
    });
    await browser.ask('Browser.close').catch(() => {});
    browser.close();
    const end = await Promise.race([ended, sleep(30_000)]);
    // The old app does not always end when it is asked right after its start.
    if (!end && old && windows) execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F']);
    else assert.ok(end, 'the app did not end when asked');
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
  // The old app loses what it took in its last half minute.
  await sleep(old ? 35_000 : 3000);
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

const before = existsSync(data) || existsSync(former);
if (old) await start(flags.includes('--signed-in') ? signedIn : signIn);
else {
  const kept = `${data}-before-${version}`;
  await start(async (app) => {
    if (flags.includes('--signed-in')) await signedIn(app);
    await screens(app);
    await signIn(app);
  });
  assert.equal(existsSync(kept), true, 'no copy of the data of before');
  assert.equal(existsSync(join(kept, 'Chromium')), before, 'the copy is not what was there');
  assert.equal(existsSync(former), false, 'the data of before did not move');
  // Started again, as after a restart of the computer.
  await start(async (app) => {
    await signedIn(app);
    await screens(app);
  });
}
// Nothing of the app before stays on this computer.
if (windows && !old) {
  const registered = (key) => {
    try {
      execFileSync('reg', ['query', key], { stdio: 'ignore' });
      return true;
    } catch {
      return false;
    }
  };
  const menu = join(process.env.APPDATA, 'Microsoft', 'Windows', 'Start Menu', 'Programs');
  const remains = () => [
    ...[
      join(process.env.LOCALAPPDATA, 'Programs', 'InstagramScrapper'),
      join(process.env.LOCALAPPDATA, 'Programs', 'InstagramScrapper.removed'),
      join(process.env.LOCALAPPDATA, 'Neostation'),
      join(menu, 'Instagram Scrapper.lnk'),
      join(menu, 'Scrapper.lnk'),
    ].filter((path) => existsSync(path)),
    ...['HKCU\\Software\\InstagramScrapper'].filter(registered),
  ];
  assert.deepEqual(remains(), [], 'something of the app before is left');
}
if (windows) {
  const left = execFileSync('tasklist', { encoding: 'utf8' }).match(/^(Scrapper|scrapper-|MuseLens|muselens-)\S*/gim);
  assert.equal(left, null, `still running: ${left}`);
}
console.log('installed: ok');

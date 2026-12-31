// Starts the built app as one that is connected, with a small script as its engine. It checks
// that the window is there before the app is ready, and that the app itself, with everything
// it hands to the updater, lets a newer version replace it: when its owner clicks, and by
// itself when nobody is there. And when that one did not work, the version before says so. A new
// app shows its window and speaks English until it is connected. Nothing opens Instagram. `node tests/starting.mjs`
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { chmod, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { launch } from './fixtures/electron.mjs';

if (process.platform === 'win32') throw new Error('The engine of this test is a shell script');
// Without the \ at its end, which on Windows would hide the quote that Playwright puts behind it.
const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const jsonl = (path) => readFileSync(path, 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);
const until = async (what, true_) => {
  for (let i = 0; i < 100; i++, await new Promise((done) => setTimeout(done, 200))) if (await true_()) return;
  assert.fail(`Not reached: ${what}`);
};

for (const how of ['clicked', 'away', 'returned']) {
  const home = await mkdtemp(join(process.env.MUSELENS_TEST_BASE ?? homedir(), '.muselens-test-'));
  const data = join(home, 'data');
  const helpers = join(home, 'helpers');
  const calls = join(home, 'calls');
  const published = join(home, 'published');
  const called = (what) => existsSync(calls) && readFileSync(calls, 'utf8').split('\n').some((line) => line.startsWith(`${what} `));
  await mkdir(helpers);
  // Connected, as far as the app can tell without asking the server.
  await mkdir(join(data, 'data', 'client'), { recursive: true, mode: 0o700 });
  await writeFile(join(data, 'data', 'client', 'bootstrap.toml'), '', { mode: 0o600 });
  // The answer comes when the test says so. The updater says that it waits for the end of the app.
  await writeFile(join(helpers, 'muselens-engine'), `#!/bin/sh
echo "$*" >> '${calls}'
case "$1" in
app-folder) echo '{"data":"${data}","refused":null}' ;;
update-look) while [ ! -e '${published}' ]; do sleep 0.1; done; echo '{"state":"ready","build":999999,"version":"9.00.00","notes":[]}' ;;
update-install) echo waiting; cat >/dev/null; echo "ended $*" >> '${calls}' ;;
*) exit 1 ;;
esac
`);
  await chmod(join(helpers, 'muselens-engine'), 0o700);
  const own = join(data, 'Chromium');
  if (how === 'away') {
    // The power went while the settings were written.
    await mkdir(own, { recursive: true, mode: 0o700 });
    await writeFile(join(own, 'settings.json'), '\0\0\0');
    await writeFile(join(own, 'settings.json.last'), JSON.stringify({ settings: { theme: { value: 'dark', own: true } } }));
  }
  if (how === 'returned') {
    await mkdir(`${data}-updates`, { mode: 0o700 });
    await writeFile(join(`${data}-updates`, 'last.json'), JSON.stringify({ build: 999999, version: '9.00.00', problem: 'no_server', at: new Date().toISOString(), failures: 1 }));
  }
  // One came back from an update that its owner pressed for, and shows itself again.
  const started = how === 'clicked' ? ['--updated', '--show'] : ['--hidden', ...(how === 'returned' ? ['--not-updated'] : [])];
  const app = await launch({
    args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root, ...started],
    env: { ...process.env, MUSELENS_DATA: data, MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources'), MUSELENS_UPDATES: '700' },
  });
  let said = '';
  app.process().stderr.on('data', (bytes) => (said += bytes));
  const ended = new Promise((done) => app.process().once('exit', done));
  const idle = (seconds) => app.evaluate(({ powerMonitor }, seconds) => void (powerMonitor.getSystemIdleTime = () => seconds), seconds);
  try {
    const page = await app.firstWindow();
    await page.getByRole('button', { name: '설정', exact: true }).waitFor();
    // The screen of a test on Linux has nothing that could minimize a window. The log tells it there.
    if (how !== 'clicked' && process.platform !== 'linux')
      assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isVisible()), false, 'the window came up by itself');
    await idle(0);
    if (how === 'returned') {
      await page.getByText('9.00.00 버전에서 앞 버전으로 돌아왔습니다. 새 버전이 서버에 닿지 못했습니다.').filter({ visible: true }).waitFor();
      await page.getByRole('button', { name: '설정', exact: true }).click();
      await page.getByRole('button', { name: '버전과 업데이트' }).click();
      await page.getByRole('heading', { name: '지난 업데이트' }).filter({ visible: true }).waitFor();
    }
    if (how === 'away') {
      await page.getByText('앱의 설정 파일을 읽지 못했습니다').waitFor();
      await page.getByText("'settings.json.broken' 이름으로").waitFor();
      assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), 'dark');
      await page.getByRole('button', { name: '확인했습니다' }).click();
      await page.getByText('앱의 설정 파일을 읽지 못했습니다').waitFor({ state: 'detached' });
      assert.equal(readFileSync(join(own, 'settings.json.broken'), 'utf8'), '\0\0\0');
    }
    await until('a look for updates', () => called('update-look'));
    await writeFile(published, '');
    if (how === 'returned') {
      // It is offered again, but not by itself before an hour has passed.
      await page.getByText('한 시간쯤 뒤에 다시').filter({ visible: true }).first().waitFor();
      await idle(3600);
      await new Promise((done) => setTimeout(done, 3000));
      assert.equal(called('update-install'), false, 'the version that did not work came again');
      await page.getByRole('button', { name: '지금 바꾸기' }).click();
    } else {
      await page.getByRole('button', { name: '설정', exact: true }).click();
      await page.getByText('9.00.00 버전이 나왔습니다').filter({ visible: true }).first().waitFor();
    }
    if (how === 'clicked') {
      // An error nobody expected opens no window that stops the app. It is told inside and kept.
      await app.evaluate(() => void setTimeout(() => { throw new Error('made for the test'); }, 0));
      await page.getByText('문제가 생겼지만 계속 일하고 있습니다').waitFor();
    }
    // Several more ticks: nothing happens under the hands of the owner.
    if (how !== 'returned') {
      await new Promise((done) => setTimeout(done, 3000));
      assert.equal(called('update-install'), false, 'the app was replaced while somebody used it');
    }
    if (how === 'away') await idle(3600);
    if (how === 'clicked') {
      await page.getByRole('button', { name: '버전과 업데이트' }).click();
      await page.getByRole('button', { name: '지금 바꾸기' }).click();
    }
    // The app makes way by itself, and only then the updater goes on.
    let gone = false;
    void ended.then(() => (gone = true));
    await until('the end of the app, which makes way for the update', () => gone);
    await until('the updater', () => called('ended'));
  } catch (error) {
    console.error(said);
    throw error;
  } finally {
    await app.close().catch(() => {});
  }
  const install = readFileSync(calls, 'utf8').split('\n').filter((line) => line.startsWith('update-install '));
  assert.equal(install.length, 1);
  assert.ok(install[0].startsWith(`update-install ${data}-updates `) && install[0].includes(` ${data} `), install[0]);
  const away = jsonl(join(data, 'Operations', 'logs', 'app.jsonl')).filter(({ code, why }) => code === 'window_put_away' && why === 'command');
  assert.equal(away.length, how === 'clicked' ? 0 : 1, how === 'clicked' ? 'the window did not come back' : 'the window came up by itself');
  const errors = jsonl(join(data, 'Operations', 'logs', 'app.jsonl')).filter(({ code }) => code === 'error').map(({ message }) => message)
    // This engine reaches no server.
    .filter((message) => !message.startsWith('The engine did not ask '));
  const unexpected = errors.filter((message) => !message.includes('made for the test') && !message.includes('settings.json.broken'));
  assert.deepEqual(unexpected, []);
  assert.equal(errors.length, how === 'returned' ? 0 : 1);
  assert.doesNotMatch(said, /ERR_INVALID_ARG_TYPE|is not a function/);
  console.log(`starting: ${how} ok`);
  await rm(home, { recursive: true, force: true });
}

{
  const home = await mkdtemp(join(process.env.MUSELENS_TEST_BASE ?? homedir(), '.muselens-test-'));
  const data = join(home, 'data');
  const helpers = join(home, 'helpers');
  await mkdir(helpers);
  await writeFile(join(helpers, 'muselens-engine'), `#!/bin/sh\n[ "$1" = app-folder ] && echo '{"data":"${data}","refused":null}'\n`, { mode: 0o700 });
  const { MUSELENS_LANGUAGE: _, ...env } = process.env;
  // As the owner opens it, and once more before it was connected.
  for (const start of ['first', 'second']) {
    const app = await launch({
      args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root],
      env: { ...env, MUSELENS_DATA: data, MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources') },
    });
    try {
      const page = await app.firstWindow();
      await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
    } finally {
      await app.close().catch(() => {});
    }
    const away = jsonl(join(data, 'Operations', 'logs', 'app.jsonl')).filter(({ code, why }) => code === 'window_put_away' && why === 'command');
    assert.equal(away.length, 0, 'a new app hid its window');
    console.log(`starting: ${start} start of a new app ok`);
  }
  await rm(home, { recursive: true, force: true });
}

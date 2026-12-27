// Starts the built app as one that is connected, with a small script as its engine. It checks
// that the window is there before the app is ready, and that the app itself, with everything
// it hands to the updater, lets a newer version replace it: when its owner clicks, and by
// itself when nobody is there. Nothing opens Instagram. `node tests/starting.mjs`
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { chmod, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron } from 'playwright';

if (process.platform === 'win32') throw new Error('The engine of this test is a shell script');
const root = fileURLToPath(new URL('..', import.meta.url));
const jsonl = (path) => readFileSync(path, 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);
const until = async (what, true_) => {
  for (let i = 0; i < 100; i++, await new Promise((done) => setTimeout(done, 200))) if (await true_()) return;
  assert.fail(`Not reached: ${what}`);
};

for (const how of ['clicked', 'away']) {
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
update-look) while [ ! -e '${published}' ]; do sleep 0.1; done; echo '{"state":"ready","build":999999,"version":"9.00.00","notes":[]}' ;;
update-install) echo waiting; cat >/dev/null; echo "ended $*" >> '${calls}' ;;
*) exit 1 ;;
esac
`);
  await chmod(join(helpers, 'muselens-engine'), 0o700);
  const app = await _electron.launch({
    args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root],
    env: { ...process.env, MUSELENS_DATA: data, MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: join(root, '..', 'mac', 'Resources'), MUSELENS_UPDATES: '700' },
  });
  let said = '';
  app.process().stderr.on('data', (bytes) => (said += bytes));
  const ended = new Promise((done) => app.process().once('exit', done));
  const idle = (seconds) => app.evaluate(({ powerMonitor }, seconds) => void (powerMonitor.getSystemIdleTime = () => seconds), seconds);
  try {
    const page = await app.firstWindow();
    await page.getByRole('button', { name: '설정', exact: true }).waitFor();
    assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isVisible()), true);
    await idle(0);
    await until('a look for updates', () => called('update-look'));
    await writeFile(published, '');
    await page.getByRole('button', { name: '설정', exact: true }).click();
    await page.getByText('9.00.00 버전이 나왔습니다').filter({ visible: true }).first().waitFor();
    if (how === 'clicked') {
      // An error nobody expected opens no window that stops the app. It is told inside and kept.
      await app.evaluate(() => void setTimeout(() => { throw new Error('made for the test'); }, 0));
      await page.getByText('문제가 생겼지만 계속 일하고 있습니다').waitFor();
    }
    // Several more ticks: nothing happens under the hands of the owner.
    await new Promise((done) => setTimeout(done, 3000));
    assert.equal(called('update-install'), false, 'the app was replaced while somebody used it');
    if (how === 'away') await idle(3600);
    else {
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
  const errors = jsonl(join(data, 'Operations', 'logs', 'app.jsonl')).filter(({ code }) => code === 'error').map(({ message }) => message);
  const unexpected = errors.filter((message) => !message.includes('made for the test'));
  assert.deepEqual(unexpected, []);
  assert.equal(errors.length, how === 'clicked' ? 1 : 0);
  assert.doesNotMatch(said, /ERR_INVALID_ARG_TYPE|is not a function/);
  console.log(`starting: ${how} ok`);
  await rm(home, { recursive: true, force: true });
}

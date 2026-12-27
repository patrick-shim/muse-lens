// Starts the built app as one that is connected, with a small script as its engine. It checks
// that the look for updates runs from inside the app, and that the window is there before
// the app is ready. Nothing opens Instagram. `node tests/starting.mjs`
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { chmod, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron } from 'playwright';

if (process.platform === 'win32') throw new Error('The engine of this test is a shell script');
const root = fileURLToPath(new URL('..', import.meta.url));
const home = await mkdtemp(join(process.env.SCRAPPER_TEST_BASE ?? homedir(), '.scrapper-test-'));
const data = join(home, 'data');
const helpers = join(home, 'helpers');
const calls = join(home, 'calls');
await mkdir(helpers);
// Connected, as far as the app can tell without asking the server.
await mkdir(join(data, 'data', 'client'), { recursive: true, mode: 0o700 });
await writeFile(join(data, 'data', 'client', 'bootstrap.toml'), '', { mode: 0o600 });
await writeFile(join(helpers, 'muselens-engine'), `#!/bin/sh\necho "$1" >> '${calls}'\n[ "$1" = update-look ] && echo '{"state":"ready","build":999999,"version":"9.00.00","notes":[]}' && exit 0\nexit 1\n`);
await chmod(join(helpers, 'muselens-engine'), 0o700);
const app = await _electron.launch({
  args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root],
  env: { ...process.env, SCRAPPER_DATA: data, SCRAPPER_HELPERS: helpers, SCRAPPER_RESOURCES: join(root, '..', 'scrapper-mac', 'Resources'), SCRAPPER_UPDATES: '700' },
});
let said = '';
app.process().stderr.on('data', (bytes) => (said += bytes));
try {
  const page = await app.firstWindow();
  await page.getByRole('button', { name: '설정', exact: true }).waitFor();
  assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isVisible()), true);
  // From inside the app, with everything it hands to the updater.
  for (let i = 0; i < 50 && !(existsSync(calls) && readFileSync(calls, 'utf8').includes('update-look')); i++) await new Promise((done) => setTimeout(done, 200));
  assert.match(readFileSync(calls, 'utf8'), /^update-look$/m);
  await page.getByRole('button', { name: '설정', exact: true }).click();
  await page.getByText('새 버전 9.00.00').first().waitFor();
  // An error nobody expected opens no window that stops the app. It is told inside and kept.
  await app.evaluate(() => void setTimeout(() => { throw new Error('made for the test'); }, 0));
  await page.getByText('문제가 생겼지만 계속 일하고 있습니다').waitFor();
  const log = readFileSync(join(data, 'Operations', 'logs', 'app.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);
  assert.ok(log.some(({ code, message }) => code === 'error' && message.includes('made for the test')));
  await app.evaluate(({ app }) => app.quit()).catch(() => {});
} finally {
  await app.close().catch(() => {});
}
assert.doesNotMatch(said, /ERR_INVALID_ARG_TYPE|Uncaught/);
console.log('starting: ok');
await rm(home, { recursive: true, force: true });

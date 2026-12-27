// Starts the built app with an empty data folder. Nothing
// is connected and nothing opens Instagram. It checks the wiring: the screen, the native
// browser view in its slot, and a clean quit. `node tests/real.mjs [folder for pictures]`
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron } from 'playwright';

const root = fileURLToPath(new URL('..', import.meta.url));
const release = JSON.parse(await readFile(join(root, '../../release.json'), 'utf8'));
const pictures = process.argv[2] && resolve(process.argv[2]);
if (pictures) await mkdir(pictures, { recursive: true });
// Not under /tmp: the storage refuses a folder that others can write to.
const data = await mkdtemp(join(process.env.MUSELENS_TEST_BASE ?? homedir(), '.muselens-test-'));
const app = await _electron.launch({
  args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root],
  env: {
    ...process.env,
    MUSELENS_DATA: data,
    MUSELENS_HELPERS: process.env.MUSELENS_HELPERS ?? join(data, 'no-helpers'),
    MUSELENS_RESOURCES: join(root, '..', process.platform === 'win32' ? 'windows' : 'mac', 'Resources'),
  },
});
const views = () =>
  app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].contentView.children.map((view) => ({
      ...view.getBounds(),
      visible: view.getVisible(),
      url: view.webContents.getURL(),
    })),
  );
const until = async (check) => {
  for (let i = 0; i < 50; i++) {
    const value = await check();
    if (value) return value;
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error('timed out');
};
const problems = [];
try {
  const page = await app.firstWindow();
  page.on('pageerror', (error) => problems.push(error.message));
  await page.getByText('아직 서버에 연결하지 않았습니다').waitFor();
  // The view is there from the start, and stays away until there is something to show.
  const quiet = async () => {
    const all = await views();
    assert.ok(all.length > 0 && all.every((v) => !v.visible && !v.url.includes('instagram.com')), 'nothing opens Instagram by itself');
  };
  await quiet();
  // Nothing outside can be reached from the screens.
  assert.equal(await page.evaluate(() => fetch('https://www.instagram.com/').then(() => true, () => false)), false);
  // Closing the window only puts it away.
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].close());
  assert.equal(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length), 1);
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].show());
  if (pictures) await page.screenshot({ path: join(pictures, 'real-collect.png') });
  const card = page.getByRole('region', { name: '버전 정보' });
  await page.locator('.version').click();
  assert.equal(await card.locator('header b').textContent(), release.version);
  await page.waitForTimeout(400);
  if (pictures) await page.screenshot({ path: join(pictures, 'real-version.png') });
  await page.keyboard.press('Escape');
  await card.waitFor({ state: 'hidden' });
  await page.getByRole('button', { name: '설정' }).click();
  await page.getByLabel('연결 코드').waitFor();
  if (pictures) await page.screenshot({ path: join(pictures, 'real-settings.png') });
  await page.getByRole('button', { name: '수집', exact: true }).click();
  await page.getByText('아직 서버에 연결하지 않았습니다').waitFor();
  await quiet();
  assert.deepEqual(problems, []);
  const closed = app.waitForEvent('close', { timeout: 15000 });
  await app.evaluate(({ app }) => app.quit()).catch(() => {});
  await closed;
  console.log('real: ok');
} finally {
  await app.close().catch(() => {});
  await rm(data, { recursive: true, force: true });
}

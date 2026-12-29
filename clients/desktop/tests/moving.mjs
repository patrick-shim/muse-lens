// Starts the built app in a home of its own that has the data folder of a version before
// 0.00.13, with a login in it. While the update may still go back the folder stays, and at a
// later start it has moved with the login. `node tests/moving.mjs`
// On a Mac MUSELENS_HELPERS=<folder of the real engine> tries that. Without it a script answers.
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { chmod, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { launch } from './fixtures/electron.mjs';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';

if (process.platform === 'win32') throw new Error('The home of this test has the folders of a Mac');
// Without the \ at its end, which on Windows would hide the quote that Playwright puts behind it.
const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const home = await mkdtemp(join(process.env.MUSELENS_TEST_BASE ?? homedir(), '.muselens-test-'));
const support = join(home, 'Library', 'Application Support');
const former = join(support, 'InstagramScrapper');
const own = join(support, 'MuseLens');
const trial = `${former}-updates/trial.json`;
await mkdir(former, { recursive: true, mode: 0o700 });
await chmod(former, 0o700);
await mkdir(`${former}-updates`, { mode: 0o700 });
await writeFile(join(former, 'preferences.json'), JSON.stringify({ theme: 'dark' }), { mode: 0o600 });
await writeFile(trial, '{}', { mode: 0o600 });
let helpers = process.env.MUSELENS_HELPERS;
if (!helpers) {
  helpers = join(home, 'helpers');
  await mkdir(helpers);
  await writeFile(
    join(helpers, 'muselens-engine'),
    `#!/bin/sh
former='${former}'; own='${own}'
case "$*" in
  'app-folder check'*) echo '{"data":"","refused":null}' ;;
  'app-folder forget'*) echo '[]' ;;
  app-folder)
    if [ -e "$former-updates/trial.json" ]; then echo "{\\"data\\":\\"$former\\",\\"due\\":false,\\"waits\\":\\"update\\",\\"both\\":false}"
    elif [ -d "$former" ]; then echo "{\\"data\\":\\"$former\\",\\"due\\":true,\\"moves\\":true,\\"both\\":false}"
    else echo "{\\"data\\":\\"$own\\",\\"due\\":false,\\"both\\":false}"; fi ;;
  'app-folder move')
    mv "$former" "$own"; mv "$former-updates" "$own-updates"
    for copy in "$former"-before-*; do mv "$copy" "$own-before-\${copy##*-before-}"; done
    echo "{\\"data\\":\\"$own\\",\\"moved\\":[[\\"$former\\",\\"$own\\"]]}" ;;
  *) exit 1 ;;
esac
`,
    { mode: 0o700 },
  );
}
const { MUSELENS_DATA: _, ...rest } = process.env;
async function start(check) {
  const app = await launch({
    args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root, '--hidden'],
    env: { ...rest, HOME: home, MUSELENS_TRIES_MOVING: '1', MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources') },
  });
  try {
    const page = await app.firstWindow();
    await page.locator(FIRST_STEPS).waitFor();
    await check(app, page);
    await app.evaluate(({ app }) => app.quit()).catch(() => {});
  } finally {
    await app.close().catch(() => {});
  }
}
const cookie = (app) =>
  app.evaluate(async ({ session }) => (await session.fromPartition('persist:instagram-proof-v1').cookies.get({ name: 'sessionid' }))[0]?.value);
const said = /앱 데이터를 MuseLens 폴더로 옮겼습니다/;
const codes = (folder) =>
  readFileSync(join(folder, 'Operations', 'logs', 'app.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields);

await start(async (app, page) => {
  assert.equal(await page.getByText(said).count(), 0);
  await app.evaluate(async ({ session }) => {
    const { cookies } = session.fromPartition('persist:instagram-proof-v1');
    await cookies.set({ url: 'https://www.instagram.com', name: 'sessionid', value: 'made-up', secure: true, expirationDate: Date.now() / 1000 + 86_400 });
    await cookies.flushStore();
  });
});
// The version before finds everything where it left it.
assert.ok(existsSync(join(former, 'Chromium')) && !existsSync(own));
assert.ok(codes(former).some(({ code, state }) => code === 'folder' && state === 'update'));

await rm(trial);
await start(async (app, page) => {
  await page.getByText(said).waitFor();
  assert.equal(await cookie(app), 'made-up');
  assert.equal(JSON.parse(readFileSync(join(own, 'Chromium', 'settings.json'), 'utf8')).settings.theme.value, 'dark');
});
assert.ok(codes(own).some(({ code, from, to }) => code === 'folder_moved' && from === former && to === own));
const left = () => readdirSync(support).filter((name) => /scrapper/i.test(name));
assert.deepEqual(left(), []);
assert.ok(readdirSync(support).some((name) => name.startsWith('MuseLens-before-')));

await start(async (app, page) => {
  assert.equal(await page.getByText(said).count(), 0);
  assert.equal(await cookie(app), 'made-up');
});
assert.deepEqual(left(), []);
console.log('moving: ok');
await rm(home, { recursive: true, force: true });

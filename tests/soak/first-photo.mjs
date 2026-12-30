// A new app and a server that was only just installed, as its owner meets them: nothing is known on
// either side. It is connected by its six digits, has the settings of the server before its first
// work, gets a profile, signs in and saves the first photos. Instagram is the made-up one.
//   node tests/soak/first-photo.mjs ADDRESS OWNER PASSWORD_FILE PHOTOS
// `server/tests/first-install.sh` calls it. The engine and `muselens` are built as for run.mjs.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { App, CLIENTS } from './world/app.mjs';
import { Instagram } from './world/instagram.mjs';
import { system } from './world/system.mjs';
import { until } from './world/waiting.mjs';

const [address, owner, password, photos] = process.argv.slice(2);
if (!photos) throw new Error('first-photo.mjs ADDRESS OWNER PASSWORD_FILE PHOTOS');
const PORT = Number(process.env.MUSELENS_SOAK_SITE_PORT ?? 18443);
const ACCOUNT = 'first_one';
const REST = 24;
const built = (...path) => resolve(fileURLToPath(new URL('../../', import.meta.url)), ...path);
const muselens = built('server/target/debug', system.program('muselens'));
const engine = built('clients/engine/target/debug', system.program('muselens-engine'));
const server = async (...words) => {
  const { stdout } = await promisify(execFile)(muselens, ['server', '--json', '--address', address, '--username', owner, '--password-file', password, ...words])
    .catch((error) => { throw new Error(`muselens server ${words.join(' ')}: ${error.stdout || error.stderr || error.message}`); });
  return JSON.parse(stdout.trim().split('\n').at(-1));
};
const began = Date.now();
const tell = (text) => console.log(`${((Date.now() - began) / 1000).toFixed(0).padStart(6)}s  ${text}`);

// Not under /tmp: the storage of the app refuses a folder that others can write to.
const around = mkdtempSync(join(homedir(), '.muselens-first-'));
let site, app;
try {
  mkdirSync(join(around, 'site'), { mode: 0o700 });
  site = await Instagram.start({ folder: join(around, 'site'), port: PORT });
  site.open(ACCOUNT, [['person', 'person'], ['person']]);
  const nobody = await server('computers', 'list');
  assert.deepEqual([nobody.computers.length, nobody.waiting.length], [0, 0], 'the server is not a new one');
  // Not what the app was made with, so it shows whose settings it has.
  await server('app-settings', 'set', 'limit_rest_hours', String(REST));

  app = new App({ around, data: system.data(around), clients: CLIENTS, engine, muselens, authority: site.authority, trusted: site.trusted, sitePort: PORT });
  await app.start();
  const before = await app.status();
  assert.equal(before.engine.connection, 'needs_code');
  tell('the app is open and knows no server');

  const connects = app.ask(['connect', address, '--name', 'First']);
  const digits = await until('the six digits', 60, async () => (await app.status()).engine.joining.digits);
  await until('the same digits on the server', 30, async () => (await server('computers', 'waiting')).waiting.some((one) => one.digits === digits));
  await server('computers', 'accept', digits);
  await connects;
  tell('connected by the six digits');

  await app.ask(['profiles', 'add', ACCOUNT, '--folder', '첫 사진']);
  // The first collection finds no sign-in and opens the page for it. Then it goes on by itself.
  const first = await app.run(['collect', ACCOUNT, '--wait', '--timeout', '60']);
  if (first.code !== 0) {
    assert.equal(first.answers.at(-1)?.error?.code, 'needs_owner', JSON.stringify(first.answers.at(-1)));
    await until('the sign-in', 60, async () => (await app.status()).signedIn === true);
  }
  const { settings } = JSON.parse(readFileSync(join(app.data, 'Chromium', 'settings.json'), 'utf8'));
  assert.equal(settings.limit_rest_hours.value, REST, 'work began without the settings of the server');
  assert.equal(settings.language.value, 'en', 'a new app of a new server speaks English');
  tell('it has the settings of the server');

  await app.finish('collect', ACCOUNT);
  const saved = readdirSync(join(photos, '첫 사진'), { recursive: true }).filter((name) => /\.\w+$/.test(name));
  assert.equal(saved.length, 3, `the folder of the photos has ${readdirSync(photos, { recursive: true }).join(', ') || 'nothing'}`);
  assert.ok(saved.every((name) => name.includes(ACCOUNT)));
  tell(`${saved.length} photos are saved: a new server and a new app work together`);
} catch (error) {
  process.exitCode = 1;
  tell(`FAILED  ${error.stack ?? error}`);
  if (app) {
    console.log(JSON.stringify(await app.status().catch(() => null)));
    for (const line of (await app.logs(200).catch(() => [])).slice(-40)) console.log(JSON.stringify(line));
  }
} finally {
  await app?.quit().catch(() => app.kill()).catch(() => {});
  await site?.stop();
  rmSync(around, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}
process.exit();

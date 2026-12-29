// The real engine moves the data folder of a version before 0.00.13 on Windows, leaves it alone
// while that is not possible, and takes away what else had the former name. Then the built app
// does the same at its start. Everything lies in a temporary LOCALAPPDATA and below a key of its
// own in the registry. The data and the entries of an installed app are only looked at.
//   node tests/moving-windows.mjs <folder with muselens-engine.exe>
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { appFolder, forgetFormer } from '../out/test/former.mjs';
import { copyBefore } from '../out/test/data-copy.mjs';
import { electron, quiet } from './fixtures/electron.mjs';

assert.equal(process.platform, 'win32', 'This check is for Windows');
const helpers = resolve(process.argv[2]);
const engine = join(helpers, 'muselens-engine.exe');
assert.ok(existsSync(engine), engine);
const root = fileURLToPath(new URL('..', import.meta.url));
const system = join(process.env.SystemRoot, 'System32');
const place = `MuseLens-tries-${randomUUID()}`;
const software = `HKCU\\Software\\${place}`;
const FORMER_ID = 'kr.co.neostation.InstagramScrapper.Chromium.Windows';

const reg = (...words) => spawnSync(join(system, 'reg.exe'), words, { encoding: 'utf8', windowsHide: true });
/** What the registry really holds for an installed app of either name. */
const real = () =>
  ['Software\\InstagramScrapper', 'Software\\MuseLens', 'Software\\Microsoft\\Windows\\CurrentVersion\\Run', 'Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall'].map(
    (key) => reg('query', `HKCU\\${key}`, '/s').stdout,
  );
const before = real();

const base = realpathSync.native(mkdtempSync(join(tmpdir(), 'moving-')));
// Every program that this test starts sees only these places.
process.env.MUSELENS_TRIES_REGISTRY = place;
delete process.env.MUSELENS_DATA;

const ask = (...words) => {
  const { status, stdout, stderr } = spawnSync(engine, ['app-folder', ...words], { encoding: 'utf8', windowsHide: true });
  assert.equal(status, 0, stderr);
  return JSON.parse(stdout);
};
const json = (file) => JSON.parse(readFileSync(file, 'utf8'));

/** A computer with 0.00.10 and a login, made by the engine's own rules about private folders. */
function computer(name) {
  const local = join(base, name);
  mkdirSync(local);
  process.env.LOCALAPPDATA = local;
  const around = join(local, 'Neostation');
  const former = join(around, 'Scrapper.Chromium');
  const own = join(local, 'MuseLens');
  mkdirSync(around);
  const client = join(former, 'data', 'client');
  const login = join(former, 'Chromium', 'Partitions', 'instagram-proof-v1', 'Network');
  for (const path of [former, join(former, 'data'), client, join(former, 'Operations'), join(former, 'Chromium')])
    assert.equal(spawnSync(engine, ['host-storage', 'create-dir', path], { windowsHide: true }).status, 0, path);
  mkdirSync(login, { recursive: true });
  writeFileSync(join(login, 'Cookies'), 'the login');
  const bootstrap = join(client, 'bootstrap.toml');
  writeFileSync(
    bootstrap,
    `bootstrap_version = 1\n\n[control_plane]\napi_url = "http://192.168.0.10:8081"\nagent_id = "${randomUUID()}"\ntoken_file = '${join(client, 'agent.token')}'\n`,
  );
  writeFileSync(join(client, 'agent.token'), 'the key');
  writeFileSync(join(former, 'preferences.json'), JSON.stringify({ theme: 'dark', bootstrapPath: bootstrap }));
  mkdirSync(`${former}-updates`);
  writeFileSync(join(`${former}-updates`, 'last.json'), '{}');
  const untouched = () => {
    assert.ok(!existsSync(own), 'nothing is in the own folder');
    assert.equal(readFileSync(join(login, 'Cookies'), 'utf8'), 'the login');
    assert.ok(readFileSync(bootstrap, 'utf8').includes('Scrapper.Chromium'));
    assert.ok(existsSync(`${former}-updates`));
  };
  const moved = () => {
    assert.ok(!existsSync(former));
    assert.deepEqual(existsSync(around) ? readdirSync(around).filter((name) => name.startsWith('Scrapper')) : [], []);
    assert.equal(readFileSync(join(own, 'Chromium', 'Partitions', 'instagram-proof-v1', 'Network', 'Cookies'), 'utf8'), 'the login');
    const connection = join(own, 'data', 'client', 'bootstrap.toml');
    assert.equal(json(join(own, 'preferences.json')).bootstrapPath, connection);
    assert.match(readFileSync(connection, 'utf8'), /^token_file = "agent\.token"$/m);
    assert.equal(readFileSync(join(own, 'data', 'client', 'agent.token'), 'utf8'), 'the key');
    assert.ok(existsSync(join(`${own}-updates`, 'last.json')));
    // The engine still takes the folder for a private one.
    assert.equal(spawnSync(engine, ['host-storage', 'check-dir', join(own, 'data', 'client')], { windowsHide: true }).status, 0);
    const look = ask();
    assert.deepEqual([look.data, look.due, look.both], [own, false, false]);
  };
  return { local, around, former, own, untouched, moved };
}

/** Holds a file as Chromium holds its own: nobody else may open it. Gives back how to let go. */
async function hold(file) {
  const shell = spawn(
    join(system, 'WindowsPowerShell', 'v1.0', 'powershell.exe'),
    ['-NoProfile', '-NonInteractive', '-Command', `$f = [IO.File]::Open($env:HELD_FILE, 'OpenOrCreate', 'ReadWrite', 'None'); 'held'; $null = [Console]::In.ReadLine(); $f.Close()`],
    { env: { ...process.env, HELD_FILE: file }, stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true },
  );
  const gone = new Promise((done) => shell.once('exit', done));
  await new Promise((done, failed) => {
    shell.stdout.once('data', done);
    void gone.then(() => failed(new Error(`${file} could not be held`)));
  });
  return async () => {
    shell.stdin.end('\n');
    await gone;
  };
}

async function itWaitsAndThenMoves() {
  const { former, own, untouched, moved } = computer('waits');
  const trial = join(`${former}-updates`, 'trial.json');
  writeFileSync(trial, '{}');
  assert.deepEqual([ask().waits, ask().due], ['update', false]);
  assert.deepEqual(ask('move').moved, []);
  assert.deepEqual(ask('forget'), []);
  untouched();
  rmSync(trial);

  // The app still runs.
  const lock = join(former, 'Chromium', 'lockfile');
  let release = await hold(lock);
  assert.deepEqual([ask().waits, ask().due], ['running', false]);
  assert.deepEqual(ask('move').moved, []);
  untouched();
  await release();
  rmSync(lock);

  // Another program has one of the files open, so Windows does not let the folder go.
  release = await hold(join(former, 'Operations', 'held'));
  assert.equal(ask().due, true);
  const kept = ask('move');
  assert.deepEqual([kept.problem, kept.data], ['not_allowed', former]);
  untouched();
  await release();

  // The settings cannot be changed, so the folder goes back.
  const preferences = join(former, 'preferences.json');
  const good = readFileSync(preferences);
  writeFileSync(preferences, 'no JSON');
  const back = ask('move');
  assert.deepEqual([back.problem, back.data], ['settings', former]);
  untouched();
  writeFileSync(preferences, good);

  // As the app does it: a copy first.
  const folder = appFolder(engine, (data) => copyBefore('0.0.13', data, true));
  assert.deepEqual([folder.state, folder.data], ['moved', own], folder.why);
  moved();
  assert.ok(existsSync(join(`${own}-before-0.0.13`, 'preferences.json')));
  assert.equal(appFolder(engine, () => assert.fail('no copy')).state, undefined);
}

function twoFoldersAreNeverMixed() {
  const { former, own } = computer('both');
  mkdirSync(own);
  writeFileSync(join(own, 'preferences.json'), '{}');
  const look = ask();
  assert.deepEqual([look.both, look.data], [true, own]);
  ask('move');
  assert.equal(readFileSync(join(own, 'preferences.json'), 'utf8'), '{}');
  assert.ok(existsSync(join(former, 'preferences.json')));
}

async function whatElseHadTheFormerNameGoes() {
  const { local, around, moved } = computer('forget');
  const program = join(local, 'Programs', 'InstagramScrapper');
  mkdirSync(program, { recursive: true });
  writeFileSync(join(program, 'notes.txt'), 'not from the setup');
  const run = `${software}\\Microsoft\\Windows\\CurrentVersion\\Run`;
  const there = (...words) => reg('query', ...words).status === 0;
  const add = (...words) => assert.equal(reg('add', ...words, '/f').status, 0);
  add(`${software}\\InstagramScrapper`, '/v', 'Build', '/t', 'REG_DWORD', '/d', '143');
  add(run, '/v', FORMER_ID, '/d', 'Scrapper.exe');
  add(run, '/v', 'Another program', '/d', 'another.exe');

  // The former folder is still in use.
  assert.deepEqual(await forgetFormer(engine, true), []);
  assert.ok(there(run, '/v', FORMER_ID) && existsSync(program));
  assert.equal(ask('move').problem, undefined);
  moved();
  // A folder that the setup did not make stays, and its notes with it.
  await forgetFormer(engine, true);
  assert.ok(existsSync(join(program, 'notes.txt')) && there(`${software}\\InstagramScrapper`));
  assert.ok(!there(run, '/v', FORMER_ID) && there(run, '/v', 'Another program'));

  writeFileSync(join(program, 'Scrapper.exe'), '');
  writeFileSync(join(program, 'unins000.exe'), '');
  // A file that another program has open: nothing of it goes, not only a part.
  const release = await hold(join(program, 'held.dll'));
  assert.deepEqual(await forgetFormer(engine, true), []);
  assert.ok(existsSync(join(program, 'Scrapper.exe')) && there(`${software}\\InstagramScrapper`));
  await release();
  const gone = await forgetFormer(engine, true);
  assert.ok(gone.includes(program) && gone.includes(`${software}\\InstagramScrapper`), String(gone));
  assert.ok(!existsSync(program) && !existsSync(`${program}.removed`) && !there(`${software}\\InstagramScrapper`) && !existsSync(around));
  assert.ok(there(run, '/v', 'Another program'));
  assert.deepEqual(await forgetFormer(engine, true), []);
  moved();
}

function otherThingsBesideItStay() {
  const { around, own } = computer('beside');
  mkdirSync(join(around, 'Another service'));
  assert.equal(ask('move').data, own);
  ask('forget');
  assert.deepEqual(readdirSync(around), ['Another service']);
}

/** The built app itself, until it has noted what became of the folder. */
async function theAppMovesIt() {
  const { former, own } = computer('app');
  // The invented files above are none that Chromium can open.
  rmSync(join(former, 'Chromium', 'Partitions'), { recursive: true });
  rmSync(join(former, 'data'), { recursive: true });
  writeFileSync(join(former, 'preferences.json'), JSON.stringify({ theme: 'dark' }));
  const log = join(own, 'Operations', 'logs', 'app.jsonl');
  const notes = () => (existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line).fields) : []);
  const starts = async (enough) => {
    const child = spawn(electron, [...quiet, root], {
      stdio: ['ignore', 'inherit', 'inherit'],
      env: { ...process.env, MUSELENS_TRIES_MOVING: '1', MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources') },
    });
    const exited = new Promise((done) => child.once('exit', done));
    try {
      for (let i = 0; !enough(); i++) {
        assert.equal(child.exitCode, null, 'the app ended by itself');
        assert.ok(i < 240, `The app noted only ${JSON.stringify(notes())}`);
        await new Promise((done) => setTimeout(done, 250));
      }
    } finally {
      spawnSync(join(system, 'taskkill.exe'), ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true });
      await exited;
    }
  };
  const moves = () => notes().filter(({ code, from, to }) => code === 'folder_moved' && from === former && to === own).length;
  const settings = join(own, 'Chromium', 'settings.json');
  await starts(() => moves() === 1 && existsSync(join(own, 'Chromium', 'Local State')) && existsSync(settings));
  assert.ok(!existsSync(former));
  assert.equal(json(settings).settings.theme.value, 'dark');
  const known = notes().length;
  await starts(() => notes().length > known);
  assert.equal(moves(), 1, 'the next start moves nothing');
  assert.ok(!existsSync(former));
}

try {
  for (const part of [itWaitsAndThenMoves, twoFoldersAreNeverMixed, whatElseHadTheFormerNameGoes, otherThingsBesideItStay, theAppMovesIt]) {
    await part();
    console.log(`moving: ${part.name}`);
  }
  assert.deepEqual(real(), before, 'the entries of an installed app are as they were');
  console.log('moving: ok');
} finally {
  reg('delete', software, '/f');
  rmSync(base, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}
assert.notEqual(reg('query', software).status, 0, 'nothing is left in the registry');

import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chmod, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import { files as plain } from './system.mjs';

const host = fileURLToPath(new URL('../../src/host', import.meta.url));
let folder, Storage, files;

before(async () => {
  // The files of the Mac refuse a folder that others may write to, as the one for passing files.
  const parent = process.env['MUSELENS_PREFERENCES_TEST_ROOT'] ?? homedir();
  await mkdir(parent, { recursive: true, mode: 0o700 });
  folder = await realpath(await mkdtemp(join(parent, 'muselens-preferences-test-')));
  await chmod(folder, 0o700);
  const outfile = join(folder, 'storage.mjs');
  await build({
    stdin: { contents: "export { Storage } from './base/storage'; export { files } from './mac/files';", resolveDir: host, loader: 'ts' },
    outfile, bundle: true, platform: 'node', format: 'esm', target: 'node24', logLevel: 'silent',
  });
  ({ Storage, files } = await import(pathToFileURL(outfile).href));
  // Windows has no owner and rights in the mode of a file, which the ones of the Mac look at.
  if (process.platform === 'win32') files = plain;
});
after(() => folder && rm(folder, { recursive: true, force: true }));

const kept = (storage, value) => writeFile(storage.preferencesPath, JSON.stringify(value), { mode: 0o600 });

test('a first start has the defaults and writes nothing', () => {
  const storage = new Storage(join(folder, 'first'), files);
  assert.deepEqual(storage.load(), {
    settings: { extensiveTracing: false }, selectedProfile: '', everybody: false, bootstrap: storage.bootstrapDefault,
  });
  assert.equal(existsSync(storage.preferencesPath), false);
});

test('what is kept counts, and reading it changes nothing', async () => {
  const storage = new Storage(join(folder, 'kept'), files);
  const bootstrap = join(folder, 'own', 'bootstrap.toml');
  await kept(storage, { selectedServerProfile: 'sample.account', bootstrapPath: bootstrap, somethingElse: true });
  const before = await readFile(storage.preferencesPath);
  assert.deepEqual(storage.load(), {
    settings: { extensiveTracing: false }, selectedProfile: 'sample.account', everybody: false, bootstrap,
  });
  assert.deepEqual(await readFile(storage.preferencesPath), before);
});

test('values of another kind are not taken for what they look like', async () => {
  const storage = new Storage(join(folder, 'wrong'), files);
  await kept(storage, { extensiveTracing: 'true', selectedServerProfile: 42, everyProfile: 1 });
  assert.deepEqual(storage.load(), {
    settings: { extensiveTracing: false }, selectedProfile: '', everybody: false, bootstrap: storage.bootstrapDefault,
  });
  for (const bootstrapPath of [42, null, 'bootstrap.toml', `${folder}/a/../bootstrap.toml`]) {
    await kept(storage, { bootstrapPath });
    assert.throws(() => storage.load(), { code: 'configuration' });
  }
});

test('extensive tracing is kept on and off again beside the rest', async () => {
  const storage = new Storage(join(folder, 'tracing'), files);
  const first = { ...storage.load(), selectedProfile: 'sample.account', everybody: true };
  for (const extensiveTracing of [true, false]) {
    const value = { ...first, settings: { extensiveTracing } };
    storage.save(value);
    assert.deepEqual(storage.load(), value);
  }
});

test('a damaged file is put aside and the defaults count', async () => {
  for (const [name, text] of [['zeros', '\0\0\0'], ['empty', ''], ['number', '7'], ['part', '{"everyProfile":true,"boot']]) {
    const storage = new Storage(join(folder, name), files);
    await writeFile(storage.preferencesPath, text, { mode: 0o600 });
    const defaults = { settings: { extensiveTracing: false }, selectedProfile: '', everybody: false, bootstrap: storage.bootstrapDefault };
    assert.deepEqual(storage.load(), defaults, name);
    assert.equal(existsSync(storage.preferencesPath), false, name);
    assert.equal(await readFile(`${storage.preferencesPath}.broken`, 'utf8'), text, name);
    storage.save({ ...defaults, everybody: true });
    assert.equal(storage.load().everybody, true, name);
  }
});

test('a file that may not be read is no damaged one', { skip: process.platform === 'win32' }, async () => {
  const storage = new Storage(join(folder, 'others'), files);
  await kept(storage, { everyProfile: true });
  await chmod(storage.preferencesPath, 0o666);
  assert.throws(() => storage.load(), { code: 'configuration' });
  assert.equal(existsSync(storage.preferencesPath), true);
});

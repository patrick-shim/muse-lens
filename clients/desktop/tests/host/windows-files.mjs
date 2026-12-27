// The private files of Windows, which only the engine reads and writes. Run it there:
//   MUSELENS_TEST_ENGINE=<path to muselens-engine.exe> node --test tests/host/windows-files.mjs
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { lstat, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { test } from 'node:test';
import { Storage } from '../../out/test/host/storage.mjs';
import { files, filesThrough } from '../../out/test/host/windows/files.mjs';

test('the settings and what the host remembers go through the engine and nothing else does', async () => {
  assert.equal(process.platform, 'win32', 'This check needs an engine for Windows');
  const engine = process.env['MUSELENS_TEST_ENGINE'];
  assert.ok(engine && isAbsolute(engine), 'Set MUSELENS_TEST_ENGINE to the engine to check');
  filesThrough(engine);
  const root = join(tmpdir(), `muselens-windows-qualification-${randomUUID()}`);
  try {
    const first = new Storage(root, files);
    const defaults = first.load();
    assert.equal(defaults.selectedProfile, '');
    assert.equal(defaults.settings.extensiveTracing, false);
    assert.equal(files.read(first.preferencesPath), null);
    const settings = { ...defaults.settings, theme: 'dark', layout: 'compact', motion: 'reduced' };
    first.save({ ...defaults, selectedProfile: 'fixture_profile', settings });
    const reopened = new Storage(root, files).load();
    assert.equal(reopened.selectedProfile, 'fixture_profile');
    assert.deepEqual(reopened.settings, settings);
    const prior = await readFile(first.preferencesPath);
    assert.throws(() => files.write(first.preferencesPath, { text: 'x'.repeat(1024) }, 512));
    assert.deepEqual(await readFile(first.preferencesPath), prior);
    assert.throws(() => files.read(join(root, 'unlisted-state.json')));
    assert.throws(() => files.write(join(root, 'unlisted-state.json'), {}));
    for (const name of ['desktop-state.json', 'caption-destinations.json', 'last-browser-failure.json']) {
      const path = join(first.operations, name);
      assert.equal(files.read(path), null);
      files.write(path, { format: 1 });
      assert.deepEqual(files.read(path), { format: 1 });
    }
    // Only the records of tracing are looked at without being read.
    files.directory(join(first.operations, 'Tracing'), true);
    const events = join(first.operations, 'Tracing', 'events-0.ndjson');
    assert.throws(() => files.check(events));
    await writeFile(events, '');
    files.check(events);
    assert.throws(() => files.check(first.preferencesPath));
  } finally {
    await rm(root, { recursive: true, force: true });
    await assert.rejects(lstat(root), { code: 'ENOENT' });
  }
});

// The engine of an installed app must accept the copy of the data that a new version made,
// once it is put back in place of the data folder. Invented files in the temporary folder;
// no app starts. Windows, where the engine is strict about who may open the folder.
//   node tests/going-back.mjs <muselens-engine.exe>
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { renameSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { copyBefore } from '../out/test/data-copy.mjs';

const engine = resolve(process.argv[2]);
const data = join(tmpdir(), `muselens-windows-qualification-${randomUUID()}`);
const copy = `${data}-before-0.0.11`;
const storage = (op, path, input) => {
  const { status, stdout } = spawnSync(engine, ['host-storage', op, path, ...(/read|write/.test(op) ? ['4096'] : [])], { input, windowsHide: true });
  assert.equal(status, 0, `${op} ${path.replace(tmpdir(), '')}`);
  return stdout.toString();
};
const folders = [data, join(data, 'Operations'), join(data, 'Chromium')];
const preferences = join(data, 'preferences.json');
try {
  for (const folder of folders) storage('create-dir', folder);
  storage('write', preferences, '{"theme":"dark"}\n');
  copyBefore('0.0.11', data, true);
  storage('write', preferences, '{"theme":"light"}\n');
  rmSync(data, { recursive: true });
  renameSync(copy, data);
  for (const folder of folders) {
    storage('check-dir', folder);
    storage('create-dir', folder);
  }
  assert.match(storage('read', preferences), /dark/);
  storage('write', preferences, '{"theme":"system"}\n');
  console.log('going back: ok');
} finally {
  for (const folder of [data, copy, `${copy}.partial`]) rmSync(folder, { recursive: true, force: true });
}

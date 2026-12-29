import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { ofScripts } from './host/system.mjs';

const { checkFolder, StartRefused } = await ofScripts('src/main/upkeep/start-refused.ts');

/** An engine that refuses every folder for this reason. */
function engine(t, refused) {
  const folder = mkdtempSync(join(tmpdir(), 'refused-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const file = join(folder, 'engine.mjs');
  writeFileSync(file, `console.log(JSON.stringify({ data: process.argv.slice(2).join(' '), refused: ${JSON.stringify(refused)} }));`);
  return file;
}

test('a folder that the engine is content with stops nothing', (t) => {
  checkFolder(engine(t, null), '/here');
});

test('the owner is told why the app does not start and what to do', (t) => {
  for (const [refused, words] of [['folder_too_long', /너무 깁니다.*짧은 경로에 두고/], ['folder_elsewhere', /네트워크에 있습니다.*이 컴퓨터의 디스크에 두고/], ['folder_closed', /쓸 수 없습니다.*권한을 바꾼 뒤/]])
    assert.throws(
      () => checkFolder(engine(t, refused), '/there'),
      (error) => error instanceof StartRefused && error.message === `${refused}: app-folder check /there` && words.test(error.why) && error.why.endsWith(' '),
    );
});

test('a reason that this version does not know still stops the app', (t) => {
  assert.throws(() => checkFolder(engine(t, 'something_new')), (error) => error.why === '');
});

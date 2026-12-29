// Names that computers and apps from before 0.00.14 still have. Whoever renames everything at
// once must not rename these: nothing fails then, the login or a shortcut is only left behind.
// They go with 0.00.51. The other ones: engine/src/former and server/crates/http/src/base/former.rs.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { FORMER_KEY_OWNER } from '../out/test/former-app.mjs';

const text = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

test('the login of an earlier version is opened with the key of that version', () => {
  assert.equal(FORMER_KEY_OWNER, 'Scrapper');
  assert.match(text('../src/main/main.ts'), /if \(locked\) app\.setName\(FORMER_KEY_OWNER\)/);
  // The same key goes from the keychain once nothing needs it.
  assert.ok(text('../../engine/src/upkeep/former/mac.rs').includes(`"${FORMER_KEY_OWNER} Safe Storage"`));
});

test('setup knows the programs and the shortcuts of 0.00.10', () => {
  const setup = text('../../windows/Scripts/MuseLens.iss');
  for (const name of ['Scrapper.exe', 'scrapper-client-engine.exe', 'scrapper-native-processor.exe']) assert.ok(setup.includes(`Name = ''${name}''`), name);
  for (const name of ['Instagram Scrapper.lnk', 'Scrapper.lnk']) assert.ok(setup.includes(`"{userprograms}\\${name}"`), name);
  assert.ok(setup.includes("'Software\\InstagramScrapper', 'Build'"));
});

test('the engine reads the key of a connection from 0.00.10', () => {
  assert.ok(text('../../engine/src/platform/windows/keys.rs').includes('b"Scrapper.Windows.Chromium.enrollment.v1"'));
});

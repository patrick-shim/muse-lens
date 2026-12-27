import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { formerApp } from '../out/test/former-app.mjs';

test('only the same app under its earlier name counts as the former one', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'former-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const app = join(folder, 'MuseLens.app');
  const old = join(folder, 'Scrapper.app');
  mkdirSync(app);
  assert.equal(formerApp(app, () => 'same'), undefined);
  mkdirSync(old);
  assert.equal(formerApp(app, () => 'same'), old);
  assert.equal(formerApp(app, (path) => path), undefined);
  // Versions before 0.00.14 had another bundle ID.
  assert.equal(formerApp(app, (path) => (path === old ? 'kr.co.neostation.InstagramScrapper' : 'kr.co.neostation.MuseLens')), old);
  assert.equal(formerApp(old, () => 'same'), undefined);
});

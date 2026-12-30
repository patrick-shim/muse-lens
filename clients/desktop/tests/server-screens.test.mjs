// The window with the screens of the server, in a real Electron and with a server that has a key
// of its own.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { electron, quiet } from './fixtures/electron.mjs';

test('the screens of the server open with its own key, get nothing of the app and lead nowhere else', { skip: process.platform === 'linux' && !process.env.DISPLAY && 'no screen', timeout: 120_000 }, async (t) => {
  const folder = mkdtempSync(join(homedir(), '.muselens-test-'));
  t.after(() => rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }));
  const script = fileURLToPath(new URL('fixtures/server-screens.mjs', import.meta.url));
  const child = spawn(electron, [...quiet, ...(process.platform === 'linux' ? ['--no-sandbox'] : []), `--user-data-dir=${folder}`, script], { stdio: ['ignore', 'pipe', 'pipe'] });
  let said = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (part) => (said += part));
  const code = await new Promise((done) => child.on('close', done));
  assert.equal(code, 0, said);
  assert.match(said, /all of it held/);
});

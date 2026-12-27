import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { verifyBrowserProbeBinding } from '../scripts/engine-binding.mjs';

// Code-only fixtures and injected execution: never read a live bundle, user
// browser, credentials, network or campaign state.
function fixture(t, source = 'current probe\n') {
  const directory = mkdtempSync(
    join(tmpdir(), 'scrapper-package-probe-'),
  );
  t.after(() => {
    rmSync(directory, { recursive: true });
    assert.equal(existsSync(directory), false);
  });
  const sourcePath = join(directory, 'source.js');
  writeFileSync(sourcePath, source, { mode: 0o600 });
  return {
    engine: join(directory, 'synthetic-engine'),
    source: sourcePath,
    digest: createHash('sha256').update(source).digest('hex'),
  };
}

test('package probe binding accepts only an engine with the present source', async (t) => {
  const input = fixture(t);
  let calls = 0;
  await verifyBrowserProbeBinding({
    ...input,
    execute: (engine, args, options) => {
      calls++;
      assert.equal(engine, input.engine);
      assert.deepEqual(args, ['--browser-probe-sha256']);
      assert.deepEqual(options, {
        encoding: 'utf8',
        timeout: 5000,
        killSignal: 'SIGKILL',
        windowsHide: true,
        maxBuffer: 65,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      return input.digest + '\n';
    },
  });
  assert.equal(calls, 1);
});

test('package probe binding refuses a stale embedded engine', async (t) => {
  const input = fixture(t);
  await assert.rejects(
    verifyBrowserProbeBinding({
      ...input,
      execute: () => createHash('sha256').update('obsolete probe').digest('hex') + '\n',
    }),
    /^Error: Embedded browser probe does not match current source\.$/,
  );
});

test('package probe binding refuses a missing source before execution', async (t) => {
  const input = fixture(t);
  rmSync(input.source);
  await assert.rejects(
    verifyBrowserProbeBinding({ ...input, execute: () => assert.fail('not started') }),
    /^Error: Browser probe source is unavailable\.$/,
  );
});

test('package probe binding refuses malformed or extra command output', async (t) => {
  const input = fixture(t);
  for (const output of [
    input.digest,
    input.digest.toUpperCase() + '\n',
    input.digest + '\r\n',
    input.digest + '\n\n',
    input.digest + '\nextra',
    ' ' + input.digest + '\n',
    input.digest.slice(0, -1) + '\n',
    Buffer.from(input.digest + '\n'),
    undefined,
  ])
    await assert.rejects(
      verifyBrowserProbeBinding({ ...input, execute: () => output }),
      /^Error: Embedded browser probe identity is malformed\.$/,
    );
});

test('package probe binding refuses unavailable, failed, timed-out or oversized execution', async (t) => {
  const input = fixture(t);
  for (const code of ['ENOENT', 'EACCES', 'ETIMEDOUT', 'ENOBUFS', 'FAILED']) {
    const error = Object.assign(Error('private native output and path'), { code });
    await assert.rejects(
      verifyBrowserProbeBinding({
        ...input,
        execute: () => {
          throw error;
        },
      }),
      /^Error: Embedded browser probe identity command failed\.$/,
    );
  }
});

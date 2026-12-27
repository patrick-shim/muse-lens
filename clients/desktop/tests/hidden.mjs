// A 200 post profile is collected with the window visible, minimized, covered and hidden:
// the same posts, and at most 20 percent slower than visible. `node tests/hidden.mjs`.
// On a Mac also from another desktop. A locked screen and sleep need a person at a real Mac or PC.
//
// A window that is out of sight is drawn about once a second, and this page waits for a frame
// before it shows more. The host asks for a picture of one dot while it works
// (BrowserHost.keepDrawing), and closing the window does what putAway does in the app.
// A closed window stays slow on Linux under Xvfb, which the app does not ship for.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build } from 'esbuild';

const root = fileURLToPath(new URL('..', import.meta.url));
const work = await mkdtemp(join(tmpdir(), 'muselens-hidden-'));
try {
  const bundle = join(work, 'host.mjs');
  await build({
    entryPoints: [join(root, 'src/host/browser.ts')],
    outfile: bundle,
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    external: ['electron'],
    logLevel: 'warning',
  });
  const awayBundle = join(work, 'away.mjs');
  await build({
    entryPoints: [join(root, 'src/main/away.ts')],
    outfile: awayBundle,
    format: 'esm',
    platform: 'node',
    logLevel: 'warning',
  });
  const result = join(work, 'result.json');
  const run = spawnSync(
    createRequire(import.meta.url)('electron'),
    [
      ...(process.platform === 'linux' ? ['--no-sandbox'] : []),
      `--user-data-dir=${join(work, 'data')}`,
      join(root, 'tests/hidden/collect.mjs'),
    ],
    {
      stdio: 'inherit',
      timeout: 600_000,
      env: { ...process.env, MUSELENS_HOST_BUNDLE: pathToFileURL(bundle).href, MUSELENS_AWAY_BUNDLE: pathToFileURL(awayBundle).href, MUSELENS_HIDDEN_RESULT: result },
    },
  );
  const { results, error } = JSON.parse(await readFile(result, 'utf8'));
  assert.equal(error, undefined);
  assert.equal(run.status, 0);
  const [visible, ...others] = results;
  for (const { name, away, posts, milliseconds } of results) {
    console.log(`${name}: ${posts.length} posts in ${milliseconds} ms ${JSON.stringify(away)}`);
  }
  assert.equal(visible.posts.length, 200);
  // A window that did not go out of sight would prove nothing.
  const away = Object.fromEntries(results.map((r) => [r.name, r.away]));
  assert.equal(away.minimized.minimized, true, 'the window was not minimized');
  assert.ok(
    process.platform === 'win32' ? away.hidden.minimized : !away.hidden.shown,
    'the window was not put away',
  );
  for (const other of others) {
    assert.deepEqual(other.posts, visible.posts, `${other.name}: posts differ`);
    assert.ok(other.milliseconds <= visible.milliseconds * 1.2, `${other.name}: more than 20 percent slower`);
  }
  console.log('hidden collection: ok');
} finally {
  await rm(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}

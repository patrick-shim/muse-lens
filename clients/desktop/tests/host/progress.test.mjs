import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chmod, lstat, mkdir, mkdtemp, realpath, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { build } from 'esbuild';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const require = createRequire(import.meta.url);
let harness, parseProgress, parseCatalog, emptyState, isClaimWait, claimWaitMessage;
before(async () => {
  const parent = process.env['MUSELENS_PROGRESS_TEST_ROOT'] ?? homedir();
  if (process.env['MUSELENS_PROGRESS_TEST_ROOT'])
    await mkdir(parent, { recursive: true, mode: 0o700 });
  harness = await realpath(await mkdtemp(join(parent, 'muselens-progress-test-')));
  await chmod(harness, 0o700);
  const outfile = join(harness, 'progress.cjs');
  const compiled = await build({
    stdin: {
      contents: `
        export { progress as parseProgress, catalog as parseCatalog } from './src/host/base/protocol.ts';
        export { emptyState } from './src/host/base/contracts.ts';
        export { isClaimWait, claimWaitMessage } from './src/host/base/run-presentation.ts';
      `,
      resolveDir: sourceRoot,
      sourcefile: 'progress-entry.ts',
      loader: 'ts',
    },
    outfile,
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'node24',
    logLevel: 'silent',
  });
  assert.equal(compiled.warnings.length, 0);
  ({ parseProgress, parseCatalog, emptyState, isClaimWait, claimWaitMessage } =
    require(outfile));
});
after(async () => {
  if (!harness) return;
  await rm(harness, { recursive: true, force: false });
  await assert.rejects(lstat(harness), { code: 'ENOENT' });
});

function snapshot(overrides = {}) {
  return {
    profile: 'fixture_profile',
    phase: 'posts',
    profile_total: 8,
    discovered: 5,
    scope_total: 5,
    coverage_closed: false,
    unresolved_count: 1,
    history_terminal: 1,
    posts_processed: 2,
    posts_deferred: 0,
    human: 3,
    uncertain: 0,
    non_human: 0,
    analysis_disabled: 0,
    analysis_errors: 0,
    saved: 3,
    filtered: 0,
    pending: 0,
    failed: 0,
    ...overrides,
  };
}

test('progress admits open acquisition but refuses false closure and malformed coverage', () => {
  const input = snapshot(),
    original = structuredClone(input);
  assert.deepEqual(parseProgress(input), input);
  assert.deepEqual(input, original);
  for (const invalid of [
    { coverage_closed: true },
    { coverage_closed: 'false' },
    { unresolved_count: -1 },
    { unresolved_count: 3 },
    { unresolved_count: 0.5 },
    { scope_total: null },
    { phase: 'completed', unresolved_count: 0, posts_processed: 4 },
    { phase: 'completed', coverage_closed: true, unresolved_count: 0, posts_processed: 3 },
    { coverage_closed: undefined },
    { unresolved_count: undefined },
    { extra: true },
  ])
    assert.throws(
      () => parseProgress(snapshot(invalid)),
      (error) => error.code === 'protocol',
    );
  assert.doesNotThrow(() =>
    parseProgress(
      snapshot({
        phase: 'discovery',
        scope_total: null,
        discovered: 2,
        unresolved_count: 0,
        history_terminal: 0,
        posts_processed: 0,
      }),
    ),
  );
  assert.doesNotThrow(() =>
    parseProgress(
      snapshot({
        phase: 'completed',
        coverage_closed: true,
        unresolved_count: 0,
        posts_processed: 4,
      }),
    ),
  );
});

test('the native claim wait remains distinct from processing progress and operator stop', () => {
  assert.doesNotMatch(claimWaitMessage, /Docker|rate limit/);
  const state = emptyState();
  state.run.phase = 'starting';
  assert.equal(isClaimWait(state.run), false);
  state.run.claimWait = 'browser_busy';
  state.run.message = claimWaitMessage;
  assert.equal(isClaimWait(state.run), true);
  state.run.progress = parseProgress(snapshot());
  assert.equal(isClaimWait(state.run), true);
  state.run.phase = 'stopping';
  assert.equal(isClaimWait(state.run), false);
});

test('progress is read without changing the state', () => {
  const state = emptyState();
  state.run.phase = 'working';
  state.run.progress = parseProgress(snapshot());
  const original = structuredClone(state);
  assert.deepEqual(state, original);

  state.run.progress = parseProgress(
    snapshot({
      phase: 'completed',
      coverage_closed: true,
      unresolved_count: 0,
      posts_processed: 4,
    }),
  );
  state.run.phase = 'completed';
});

test('catalog and progress accept only canonical bounded folder components', () => {
  const frame = {
    v: 1,
    type: 'profiles',
    profiles: [],
    recovery: null,
    saved_runs: [],
    can_save_current: false,
    cooldown_readiness: 'blocked',
  };
  const choice = { id: 1, username: 'sample.account' };
  const catalogRow = (row) => parseCatalog({ ...frame, profiles: [row] }).profiles[0];
  assert.deepEqual(catalogRow(choice), choice);
  for (const folder of ['소나무', 'Photo Archive #1', '가'.repeat(85)]) {
    const row = { ...choice, folder };
    assert.deepEqual(catalogRow(row), row);
    assert.equal(parseProgress(snapshot({ folder })).folder, folder);
  }
  for (const folder of [
    null,
    '',
    ' 소나무',
    '소나무.',
    '소나무'.normalize('NFD'),
    '가'.repeat(86),
    'directory/소나무',
    'directory\\소나무',
    'bad\u200bname',
    'bad\u0085name',
    'bad\ud800name',
    'CON.jpg',
    '.inſtagram-tmp',
  ]) {
    assert.throws(() => catalogRow({ ...choice, folder }), (error) => error.code === 'protocol');
    assert.throws(() => parseProgress(snapshot({ folder })), (error) => error.code === 'protocol');
  }
  assert.throws(() => catalogRow({ ...choice, folder: '소나무', root: 'other' }));
  assert.throws(() => parseProgress(snapshot({ folder: '소나무', root: 'other' })));
});

test('completed ownership skips have exact identities and preserve pending guards', () => {
  const closed = snapshot({
    phase: 'completed',
    coverage_closed: true,
    unresolved_count: 0,
    posts_processed: 2,
    ownership_skipped_count: 2,
    ownership_skipped: ['First', 'Second'],
  });
  const state = emptyState();
  state.run.phase = 'completed';
  state.run.progress = parseProgress(closed);
  for (const invalid of [
    { ownership_skipped: ['First', 'First'] },
    { ownership_skipped: ['First', 'https://bad'] },
    { ownership_skipped_count: 3 },
    { pending: 1 },
    { unresolved_count: 1 },
    { posts_deferred: 1 },
  ])
    assert.throws(() => parseProgress({ ...closed, ...invalid }), (e) => e.code === 'protocol');
});

test('acquisition skips finish remaining scope with readable reasons and strict identities', () => {
  const skipped = [
    { shortcode: 'NoMedia', stage: 'carousel', reason: 'carousel_incomplete' },
    { shortcode: 'GonePhoto', stage: 'download', reason: 'download_failed' },
  ];
  const closed = snapshot({
    phase: 'completed', coverage_closed: true, unresolved_count: 0,
    posts_processed: 1, ownership_skipped_count: 1, ownership_skipped: ['NoOwner'],
    acquisition_skipped_count: 2, acquisition_skipped: skipped,
  });
  const state = emptyState();
  state.run.phase = 'completed';
  state.run.progress = parseProgress(closed);
  for (const invalid of [
    { acquisition_skipped_count: 3 },
    { acquisition_skipped: [skipped[0], skipped[0]] },
    { acquisition_skipped: [{ ...skipped[0], shortcode: 'NoOwner' }, skipped[1]] },
    { acquisition_skipped: [{ ...skipped[0], stage: 'download' }, skipped[1]] },
    { acquisition_skipped: [{ ...skipped[0], reason: 'private_arbitrary_reason' }, skipped[1]] },
    { acquisition_skipped: [{ ...skipped[0], extra: true }, skipped[1]] },
    { acquisition_skipped: [{ ...skipped[0], shortcode: 'https://bad.invalid/' }, skipped[1]] },
    { pending: 1 }, { posts_deferred: 1 },
  ]) assert.throws(() => parseProgress({ ...closed, ...invalid }), (e) => e.code === 'protocol');
  const unpaired = { ...closed };
  delete unpaired.acquisition_skipped_count;
  assert.throws(() => parseProgress(unpaired), (e) => e.code === 'protocol');
});

test('large skip reports keep full totals while displaying the bounded reason list', () => {
  const visible = Array.from({ length: 500 }, (_, index) => ({
    shortcode: `Skipped${index}`, stage: 'carousel', reason: 'carousel_incomplete',
  }));
  const state = emptyState();
  state.run.phase = 'completed';
  state.run.progress = parseProgress(snapshot({
    phase: 'completed', scope_total: 505, coverage_closed: true, unresolved_count: 0,
    history_terminal: 2, posts_processed: 0,
    acquisition_skipped_count: 503, acquisition_skipped: visible,
  }));
  assert.throws(() => parseProgress({ ...state.run.progress, acquisition_skipped: visible.slice(1) }), (e) => e.code === 'protocol');
});

test('membership ignores retain original scope and readable reasons with strict stage pairing', () => {
  const skips = Array.from({ length: 28 }, (_, index) => ({
    shortcode: `Registered${index}`, stage: 'membership',
    reason: index % 2 ? 'membership_unavailable' : 'membership_unverified',
  }));
  const state = emptyState();
  state.run.phase = 'completed';
  state.run.progress = parseProgress(snapshot({
    phase: 'completed', scope_total: 433, profile_total: 405, discovered: 405,
    history_terminal: 403, posts_processed: 2, coverage_closed: true, unresolved_count: 0,
    acquisition_skipped_count: 28, acquisition_skipped: skips,
  }));
  for (const invalid of [
    { ...skips[0], reason: 'media_unavailable' },
    { ...skips[0], stage: 'media' },
    { ...skips[0], reason: 'membership_unknown' },
    { ...skips[0], reason: ['membership_unverified'] },
  ]) assert.throws(() => parseProgress({ ...state.run.progress, acquisition_skipped: [invalid, ...skips.slice(1)] }), (e) => e.code === 'protocol');
  assert.throws(() => parseProgress({ ...state.run.progress, unresolved_count: 1 }), (e) => e.code === 'protocol');
});

test('a visit tells how many posts it left for the next one, and an engine of before tells nothing of it', () => {
  const closed = { phase: 'completed', coverage_closed: true, unresolved_count: 0, posts_processed: 4 };
  // The posts that were left are none of the job: it is complete without them.
  for (const more of [{ posts_left: 0 }, { posts_left: 120 }, { ...closed, posts_left: 120 }])
    assert.deepEqual(parseProgress(snapshot(more)), snapshot(more));
  assert.equal(Object.hasOwn(parseProgress(snapshot()), 'posts_left'), false);
  for (const invalid of [{ posts_left: -1 }, { posts_left: 0.5 }, { posts_left: '3' }, { posts_left: null }, { posts_left: 1e10 }, { ...closed, scope_total: 125, posts_left: 120 }])
    assert.throws(() => parseProgress(snapshot(invalid)), (error) => error.code === 'protocol', JSON.stringify(invalid));
});

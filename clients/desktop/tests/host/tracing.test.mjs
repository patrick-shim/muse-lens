import assert from 'node:assert/strict';
import {
  chmod,
  link,
  lstat,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  realpath,
  rename,
  rm,
  stat,
  symlink,
  writeFile,
} from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test, { after } from 'node:test';
import { assertPrivate, engineOfScripts, files as privateFiles, programs } from './system.mjs';

const { TraceLog } = await import('../../out/test/host/base/trace.mjs');
const { TraceLines } = await import('../../out/test/host/base/protocol.mjs');
const { EngineHost } = await engineOfScripts();
const contractPath = fileURLToPath(new URL('../../../shared/Resources/trace-contract.json', import.meta.url));
const segment = 2 * 1024 * 1024;
const limit = 16 * 1024 * 1024;
const event = (level = 'info', facts = { operation: 'media', reason: 'normal' }) => ({
  v: 1,
  type: 'trace',
  stage: 'carousel',
  event: 'observe',
  level,
  context: {
    campaign_id: '11111111-1111-4111-8111-111111111111',
    job_id: '22222222-2222-4222-8222-222222222222',
    run_id: '33333333-3333-4333-8333-333333333333',
    profile: 'fixture_profile',
    shortcode: 'FixturePost',
    slide: 1,
  },
  facts,
});
// Whatever a failed test leaves goes too.
const made = [];
after(() => Promise.all(made.map((root) => rm(root, { recursive: true, force: true }))));
async function fixture() {
  const parent = await realpath(process.env['MUSELENS_TRACE_TEST_ROOT'] ?? homedir());
  const root = await realpath(await mkdtemp(join(parent, 'muselens-tracing-test-')));
  made.push(root);
  await chmod(root, 0o700);
  return {
    root,
    directory: join(root, 'tracing'),
    async close() {
      await rm(root, { recursive: true, force: false });
      await assert.rejects(lstat(root), { code: 'ENOENT' });
    },
  };
}
async function files(directory) {
  return Promise.all(
    (await readdir(directory)).map(async (name) => ({
      name,
      bytes: await readFile(join(directory, name)),
      info: await stat(join(directory, name)),
    })),
  );
}
function lines(rows) {
  return rows.flatMap((row) =>
    row.bytes.toString('utf8').trim().split('\n').filter(Boolean).map(JSON.parse),
  );
}

test(
  'tracing is opt-in, closed, bounded under pressure and preserves failure context',
  { timeout: 10000 },
  async () => {
    const f = await fixture();
    const notifications = [];
    const log = new TraceLog(f.directory, privateFiles, contractPath, (status) => {
      notifications.push(status);
      throw Error('observer');
    });
    try {
      await log.setEnabled(false);
      log.recordNative(event());
      assert.equal(log.status().writtenEvents, 0);
      assert.deepEqual(await readdir(f.directory), []);
      await log.setEnabled(true);
      const nativeLoss = event('warning', { dropped_count: 7, outcome: 'suppressed' });
      log.recordNative(nativeLoss);
      assert.equal(
        log.status().droppedEvents,
        7,
        'native loss notices contribute once to capture health',
      );
      let getterRan = false;
      const accessor = { ...event() };
      Object.defineProperty(accessor, 'stage', {
        enumerable: true,
        get() {
          getterRan = true;
          return 'carousel';
        },
      });
      for (const bad of [
        { ...event(), raw: 'PRIVATE_BODY_CANARY' },
        { ...event(), facts: { reason: 'PRIVATE_REASON_CANARY' } },
        { ...event(), facts: { resolver_stage: 'PRIVATE_RESOLVER_CANARY' } },
        { ...event(), facts: { resolver_popup_code: 100 } },
        { ...event(), facts: { resolver_popup_code: '1' } },
        { ...event(), facts: { url: 'https://cdn.example.test/PRIVATE_SIGNED_URL' } },
        { ...event(), facts: { digest: 'PRIVATE_HASH_CANARY' } },
        { ...event(), context: { path: '/PRIVATE_PATH_CANARY' } },
        { ...event(), facts: { operation: 'unknown_operation' } },
        { ...event(), facts: { misfit: 'PRIVATE VALUE CANARY' } },
        { ...event(), duration_ms: Infinity },
        accessor,
      ])
        log.recordNative(bad);
      assert.equal(getterRan, false);
      for (let index = 0; index < 1500; index++)
        log.recordHost(event('info', { operation: 'media', observed_count: index }));
      log.recordHost(event('error', { reason: 'carousel_control_not_visible', operation: 'next' }));
      const resolver = {
        ...event('warning', {
          phase: 'publication',
          resolver_stage: 'preclose_article_moved',
          resolver_popup_code: 1,
          misfit: 'JobWorklistResponse.posts.0.discovery_position:maximum',
        }),
        stage: 'navigation',
      };
      log.recordNative(resolver);
      await log.setEnabled(false);
      const status = log.status(),
        stored = await files(f.directory);
      assert.equal(status.state, 'off');
      assert(status.writtenEvents > 0);
      assert(status.droppedEvents > 1000);
      assert.equal(
        status.storedBytes,
        stored.reduce((sum, row) => sum + row.bytes.length, 0),
      );
      assert(status.storedBytes <= limit);
      assertPrivate(await stat(f.directory));
      for (const { info } of stored) {
        assert.equal(info.nlink, 1);
        assertPrivate(info);
      }
      const failure = lines(stored.filter((row) => row.name.startsWith('failures-')));
      assert(failure.some((row) => row.record.facts.reason === 'carousel_control_not_visible'));
      const projectedResolver = failure.filter((row) => row.record.facts.resolver_stage !== undefined);
      assert.equal(projectedResolver.length, 1);
      assert.deepEqual(projectedResolver[0].record.facts, resolver.facts);
      const context = lines(stored.filter((row) => row.name.startsWith('context-')));
      assert(context.some((row) => row.record.facts.observed_count > 1000));
      assert(context.some((row) => row.record.facts.reason === 'carousel_control_not_visible'));
      assert.doesNotMatch(
        stored.map((row) => row.bytes.toString('utf8')).join(''),
        /PRIVATE_|https?:\/\/|digest|raw/,
      );
      assert(notifications.length < 15, 'counter updates do not publish once per record');
      const written = status.writtenEvents;
      log.recordHost(event());
      assert.equal(log.status().writtenEvents, written);
    } finally {
      await log.close();
      await f.close();
    }
  },
);

test(
  'tracing preserves closed carousel revalidation identity facts and refuses private or invalid values',
  { timeout: 20_000 },
  async () => {
    const f = await fixture();
    const log = new TraceLog(f.directory, privateFiles, contractPath);
    const booleans = ['expected_signature_valid', 'actual_signature_valid'];
    const integers = [
      'expected_strong_count',
      'actual_strong_count',
      'expected_fallback_count',
      'actual_fallback_count',
      'expected_blob_count',
      'actual_blob_count',
      'strong_match_count',
      'fallback_match_count',
      'identity_match_count',
    ];
    const enums = ['expected_source_class', 'actual_source_class'];
    const accepted = ['invalid', 'strong_only', 'fallback_only', 'mixed'].map(
      (sourceClass, index) => ({
        ...event('info', {
          phase: 'carousel_revalidation',
          operation: 'revalidate',
          kind: 'video',
          expected_signature_valid: index !== 0,
          actual_signature_valid: index !== 0,
          ...Object.fromEntries(
            integers.map((key) => [key, index === 0 ? 0 : index === 1 ? 65536 : index]),
          ),
          expected_source_class: sourceClass,
          actual_source_class: sourceClass,
        }),
      }),
    );
    try {
      await log.setEnabled(false);
      log.recordNative(accepted[0]);
      assert.equal(log.status().writtenEvents, 0);
      assert.deepEqual(await readdir(f.directory), []);

      await log.setEnabled(true);
      for (const frame of accepted) log.recordNative(frame);
      const invalid = [];
      const replace = (key, value) => ({
        ...accepted[3],
        facts: { ...accepted[3].facts, [key]: value },
      });
      for (const key of booleans)
        for (const value of [0, 'true', null]) invalid.push(replace(key, value));
      for (const key of integers)
        for (const value of [-1, 65537, 1.5, NaN, Infinity, '1', null])
          invalid.push(replace(key, value));
      for (const key of enums)
        for (const value of ['unknown', 'blob:https://PRIVATE_SOURCE_CANARY', null, 0])
          invalid.push(replace(key, value));
      for (const key of ['raw_signature', 'source_url', 'source_token', 'hash', 'private'])
        invalid.push(replace(key, 'PRIVATE_IDENTITY_CANARY'));
      let getterRan = false;
      const accessor = { ...accepted[3].facts };
      Object.defineProperty(accessor, 'actual_source_class', {
        enumerable: true,
        get() {
          getterRan = true;
          return 'PRIVATE_ACCESSOR_CANARY';
        },
      });
      invalid.push({ ...accepted[3], facts: accessor });
      for (const frame of invalid) log.recordNative(frame);
      await log.setEnabled(false);

      assert.equal(getterRan, false);
      assert.equal(log.status().state, 'off');
      assert.equal(log.status().writtenEvents, accepted.length);
      assert.equal(log.status().droppedEvents, invalid.length);
      const stored = await files(f.directory);
      const captured = lines(stored);
      assert.equal(captured.length, accepted.length);
      assert(captured.every((row) => row.source === 'native'));
      assert.deepEqual(
        captured.map((row) => row.record.facts),
        accepted.map((frame) => frame.facts),
      );
      assert.doesNotMatch(
        stored.map((row) => row.bytes.toString('utf8')).join(''),
        /PRIVATE_|https?:\/\/|blob:|raw_signature|source_url|source_token|"hash"|"private"/,
      );
      log.recordNative(accepted[3]);
      assert.equal(log.status().writtenEvents, accepted.length);
    } finally {
      await log.close();
      await f.close();
    }
  },
);

test(
  'tracing rotation caps eight owned segments and reserves failures from information floods',
  { timeout: 10000 },
  async () => {
    const f = await fixture();
    await mkdir(f.directory, { mode: 0o700 });
    const seed = Buffer.from(
      JSON.stringify({
        recorded_at: '2026-01-01T00:00:00.000Z',
        source: 'host',
        sequence: 1,
        record: event(),
      }) + '\n',
    );
    const size = Math.floor((segment - 32) / seed.length) * seed.length;
    const block = Buffer.alloc(size);
    for (let offset = 0; offset < size; offset += seed.length) seed.copy(block, offset);
    for (const [bucket, count] of [
      ['events', 4],
      ['failures', 2],
      ['context', 2],
    ])
      for (let index = 0; index < count; index++)
        await writeFile(join(f.directory, `${bucket}-${index}.ndjson`), block, { mode: 0o600 });
    const before = (await files(f.directory)).filter((row) => !row.name.startsWith('events-'));
    const log = new TraceLog(f.directory, privateFiles, contractPath);
    try {
      await log.setEnabled(true);
      for (let index = 0; index < 4; index++) log.recordHost(event());
      await log.setEnabled(false);
      for (const row of before)
        assert((await readFile(join(f.directory, row.name))).equals(row.bytes));
      await log.setEnabled(true);
      log.recordHost(event('error', { reason: 'unchanged_slide', operation: 'next' }));
      await log.setEnabled(false);
      const stored = await files(f.directory);
      assert(stored.length <= 8);
      assert(stored.every((row) => row.bytes.length <= segment));
      assert.equal(
        log.status().storedBytes,
        stored.reduce((sum, row) => sum + row.bytes.length, 0),
      );
      assert(log.status().storedBytes <= limit);
      assert(
        lines(stored.filter((row) => row.name.startsWith('failures-'))).some(
          (row) => row.record.facts.reason === 'unchanged_slide',
        ),
      );
    } finally {
      await log.close();
      await f.close();
    }
  },
);

test(
  'tracing refuses substituted files and ancestry, while Clear recovers owned interrupted output',
  { timeout: 10000 },
  async () => {
    // Only an administrator of Windows may make a symbolic link.
    const links = process.platform === 'win32' ? ['hardlink'] : ['symlink', 'hardlink'];
    for (const attack of [...links, 'ancestor', 'partial', 'oversize']) {
      const f = await fixture();
      await mkdir(f.directory, { mode: 0o700 });
      const victim = join(f.root, 'victim');
      await writeFile(victim, 'PRIVATE_VICTIM_CANARY', { mode: 0o600 });
      const output = join(f.directory, 'events-0.ndjson');
      if (attack === 'symlink') await symlink(victim, output);
      if (attack === 'hardlink') await link(victim, output);
      if (attack === 'partial') await writeFile(output, '{', { mode: 0o600 });
      if (attack === 'oversize')
        await writeFile(output, Buffer.alloc(segment + 1, 10), { mode: 0o600 });
      const log = new TraceLog(f.directory, privateFiles, contractPath);
      try {
        await log.setEnabled(true);
        if (attack === 'ancestor') {
          assert.equal(log.status().state, 'recording');
          await rename(f.directory, join(f.root, 'retired'));
          await mkdir(f.directory, { mode: 0o700 });
        }
        log.recordHost(event());
        await log.setEnabled(false);
        assert.equal(log.status().state, 'unavailable');
      if (attack === 'ancestor')
        assert.equal(log.status().droppedEvents, 1, 'the dequeued failed write is counted once');
        assert.equal(await readFile(victim, 'utf8'), 'PRIVATE_VICTIM_CANARY');
        if (attack === 'ancestor') assert.deepEqual(await readdir(f.directory), []);
        else assert.equal((await lstat(output)).isSymbolicLink(), attack === 'symlink');
      } finally {
        await log.close();
        await f.close();
      }
    }
  },
);

test(
  'stderr trace corruption and observer failures leave primary engine validation intact',
  { timeout: 20_000 },
  async () => {
    const parser = new TraceLines();
    assert.deepEqual([...parser.accept(Buffer.from('x'.repeat(9000) + '\n'))], [null]);
    const encoded = JSON.stringify(event());
    assert.deepEqual([...parser.accept(Buffer.from(encoded.slice(0, 20)))], []);
    assert.equal([...parser.accept(Buffer.from(encoded.slice(20) + '\n'))][0].type, 'trace');
    parser.accept(Buffer.from('{')).next();
    assert.equal(parser.finish(), true);
    const f = await fixture();
    const log = new TraceLog(f.directory, privateFiles, contractPath);
    const enginePath = join(f.root, 'engine.mjs');
    const finish = { v: 1, type: 'result', ok: true, message: 'Finished.', summary: {} };
    const finalTrace = {
      ...event(),
      stage: 'lifecycle',
      event: 'end',
      facts: { outcome: 'succeeded' },
    };
    await writeFile(
      enginePath,
      `#!${process.execPath}\nimport{createInterface}from'node:readline';const input=createInterface({input:process.stdin});input.once('line',()=>{process.stderr.write(${JSON.stringify(encoded + '\n')});process.stderr.write('x'.repeat(9000)+'\\n');process.stderr.write('{bad json}\\n');process.stdout.write(${JSON.stringify(JSON.stringify(finish) + '\n')},()=>setTimeout(()=>{process.stderr.write(${JSON.stringify(JSON.stringify(finalTrace) + '\n')});process.stderr.end('{',()=>process.exit(0));},20));});`,
      { mode: 0o700 },
    );
    const received = [],
      events = [];
    const host = new EngineHost({
      enginePath,
      processorPath: enginePath,
      resources: f.root,
      cwd: f.root,
      programs: programs(),
      browser: async () => {
        throw Error('No browser request expected');
      },
      event: (...args) => events.push(args),
      progress: () => {},
      catalog: () => {},
      trace: (frame) => {
        received.push(frame);
        log.recordNative(frame);
        throw Error('observer');
      },
    });
    try {
      await log.setEnabled(true);
      const outcome = await host.run('check', join(f.root, 'bootstrap.toml'));
      await log.setEnabled(false);
      assert.equal(outcome.result.ok, true);
      assert.equal(outcome.transportValid, true);
      assert.equal(outcome.exitCode, 0);
      assert.deepEqual(events, []);
      assert(
        received.some((frame) => frame?.stage === 'lifecycle' && frame.event === 'end'),
        'late trace after stdout result remains visible',
      );
      assert(log.status().droppedEvents >= 2);
      assert(lines(await files(f.directory)).some((row) => row.record.stage === 'lifecycle'));
      // The unchanged stdout path still rejects a non-primary diagnostic frame.
      await writeFile(
        enginePath,
        `#!${process.execPath}\nprocess.stdin.once('data',()=>{process.stdout.write(${JSON.stringify(encoded + '\n' + JSON.stringify(finish) + '\n')},()=>process.exit(0));});`,
        { mode: 0o700 },
      );
      const rejected = await host.run('check', join(f.root, 'bootstrap.toml'));
      assert.equal(rejected.transportValid, false);
      assert.equal(rejected.result.ok, false);
    } finally {
      await host.stop();
      await log.close();
      await f.close();
    }
  },
);

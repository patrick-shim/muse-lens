// What the engine tells about the profiles and the work, as its own test wrote it down
// (engine/src/campaign/runtime.rs), goes through the same door as in the app.
import assert from 'node:assert/strict';
import { chmod, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { viewFromState, hostCommands } from '../../out/test/engine-view.mjs';
import { engineOfScripts, programs } from './system.mjs';

const { EngineHost } = await engineOfScripts();
const told = (await readFile(new URL('../fixtures/engine-profiles.jsonl', import.meta.url), 'utf8')).trim().split('\n').map((line) => JSON.parse(line));

async function read(frame, ok) {
  const root = await realpath(await mkdtemp(join(tmpdir(), 'muselens-catalog-test-')));
  await chmod(root, 0o700);
  const enginePath = join(root, 'engine.mjs');
  const result = { v: 1, type: 'result', ok, message: ok ? 'Finished.' : 'Away.', summary: ok ? { profiles: frame.profiles?.length } : {} };
  await writeFile(
    enginePath,
    `#!${process.execPath}\nprocess.stdin.resume();process.stdout.write(${JSON.stringify([frame, result].map((v) => JSON.stringify(v) + '\n').join(''))},()=>process.exit(${ok ? 0 : 1}));`,
    { mode: 0o700 },
  );
  const events = [];
  const host = new EngineHost({
    enginePath, processorPath: enginePath, resources: root, cwd: root, programs: programs(),
    browser: async () => '', progress() {}, catalog() {}, event: (level, message) => events.push(`${level} ${message}`),
  });
  try {
    return { outcome: await host.run('profiles', join(root, 'bootstrap.toml')), events };
  } finally {
    await host.stop();
    await rm(root, { recursive: true });
  }
}

const state = ({ profiles, recovery, saved_runs, can_save_current }) => ({
  connection: { phase: 'ready', server: '', message: '', bootstrapSelected: true },
  profiles, selectedProfile: recovery?.profile_username ?? '', mode: recovery?.profile_username === null ? 'all' : 'one',
  recovery: { current: recovery, saved: saved_runs, canSave: can_save_current },
  run: { phase: 'idle', message: '', startedAt: null, updatedAt: null, progress: null },
  browser: { address: '' }, preferences: { extensiveTracing: false }, activity: [],
});

test('the app reads everything that the engine can tell about the work', async () => {
  // Also a run over all profiles that is ready, that waits for its photos, and that could not be looked at.
  const seen = new Set(told.filter(({ frame }) => frame.recovery?.profile_username === null).map(({ frame }) => frame.cooldown_readiness));
  assert.deepEqual([...seen].sort(), ['blocked', 'pending_processing', 'ready', 'temporarily_unverified']);
  await Promise.all(
    told.map(async ({ case: name, ok, frame }) => {
      const { outcome, events } = await read(frame, ok);
      assert.equal(outcome.transportValid, true, `${name}: ${events}`);
      assert.equal(outcome.result.ok, ok, name);
      const { profiles, recovery, saved_runs, can_save_current, cooldown_readiness } = frame;
      assert.deepEqual(outcome.catalog, { profiles, recovery, saved_runs, can_save_current, cooldown_readiness }, name);
      assert.deepEqual(events, [], name);
    }),
  );
});

test('work over all profiles goes on, and is put aside for another profile', () => {
  const { frame } = told.find(({ case: name }) => name === 'all, queued, pending 0, parked false');
  const host = state(frame);
  const { engine, serverReachable } = viewFromState(host);
  assert.equal(serverReachable, true);
  assert.equal(engine.selected, '');
  assert.deepEqual(engine.unfinished, { canResume: true, canRetry: false });
  assert.deepEqual(hostCommands(host, { type: 'resume' }), [{ type: 'resume' }]);
  assert.deepEqual(hostCommands(host, { type: 'all-profiles' }), []);
  const [aside, pick] = hostCommands(host, { type: 'select-profile', name: 'fixture_profile' });
  assert.deepEqual(aside, { type: 'save-current' });
  assert.deepEqual(pick({ ...host, recovery: { ...host.recovery, current: null } }), { type: 'select-profile', username: 'fixture_profile' });
});

test('an answer that cannot be read is told with its reason, and nothing of its contents', async () => {
  const { frame } = told.find(({ case: name }) => name === 'one, queued, pending 0, parked false');
  for (const [wrong, reason] of [
    [{ ...frame, more: 'secret' }, 'fields more'],
    [{ ...frame, recovery: { ...frame.recovery, profile_username: 'Not a name' } }, 'recovery'],
    [{ ...frame, saved_runs: [frame.recovery] }, 'the same run twice'],
  ]) {
    const { outcome, events } = await read(wrong, true);
    assert.equal(outcome.transportValid, false);
    assert.deepEqual(events, [`error The app could not read what its engine told: profiles, profiles, ${reason}.`]);
  }
  const lost = { ...state(frame), connection: { phase: 'error', server: '', message: '', bootstrapSelected: true } };
  assert.equal(viewFromState(lost).engine.connection, 'problem');
  assert.equal(viewFromState({ ...lost, connection: { ...lost.connection, situation: 'server_unread' } }).engine.connection, 'unread');
});

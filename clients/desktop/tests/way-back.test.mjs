import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parseCommand } from '../out/test/commands.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';
import { state } from './fixtures/host-state.mjs';

test('a setting of all computers that was changed is told with the way back, and one press takes it', async () => {
  const kept = {
    '/photo-choice': { choice: 'person', any_trace_from: 0.291, person_from: 0.4 },
    '/speed': { speed: 'normal', offers: [{ speed: 'normal' }, { speed: 'fast' }], used: [], hours: { on: true, windows: [{ from: 600, to: 780 }] } },
  };
  const backend = new EngineBackend({
    own: new Own(),
    askLibrary: async ({ method, path, body }) => {
      if (!kept[path]) return { status: 404 };
      if (method === 'PUT') Object.assign(kept[path], body.hours ? { hours: { ...kept[path].hours, ...body.hours } } : body);
      return { status: 200, body: structuredClone(kept[path]) };
    },
  });
  const now = state();
  backend.host = { setHandsOn() {}, controller: { busy: false, state: now, async execute() { return { ok: true, message: '' }; } } };
  backend.publish(now);
  await new Promise((done) => setTimeout(done, 5));
  for (const slip of [
    { type: 'photo-choice', choice: 'any_trace' },
    { type: 'photo-choice', choice: 'any_trace', from: 0.2 },
    { type: 'speed', speed: 'fast' },
    { type: 'hours', on: false },
    { type: 'hours', on: true, windows: [{ from: 0, to: 1440 }] },
  ]) {
    const before = structuredClone(kept);
    assert.deepEqual(await backend.command(slip), { ok: true });
    assert.notDeepEqual(kept, before);
    const { said, undo } = backend.view();
    assert.match(said, /바꿨습니다/);
    assert.deepEqual(parseCommand(undo.command), undo.command, 'the screen may ask for it');
    assert.deepEqual(await backend.command(undo.command), { ok: true });
    if (!slip.from) assert.deepEqual(kept, before);
    // The line belongs to the other choice, and stays where it was put.
    else assert.match(backend.view().said, /선은 새로 정한 곳에/);
  }
  // The same once more changes nothing, so there is nothing to take back.
  await backend.command({ type: 'speed', speed: 'normal' });
  assert.deepEqual([backend.view().said, backend.view().undo], [undefined, undefined]);
  backend.close();
});

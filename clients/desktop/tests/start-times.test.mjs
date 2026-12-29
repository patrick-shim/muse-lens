import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ofScripts } from './host/system.mjs';

const { StartTimes } = await ofScripts('src/main/upkeep/start-times.ts');

test('each part of a start counts from the end of the one before', () => {
  let now = 1_400;
  const times = new StartTimes(1_000.4, () => now);
  times.done('program');
  now = 1_450;
  times.done('folder');
  assert.deepEqual(times.fields, { program_ms: 400, folder_ms: 50, total_ms: 450 });
});

test('a system that does not say when it began still gives the rest', () => {
  let now = 1_000;
  const times = new StartTimes(null, () => now);
  times.done('program');
  now = 1_030;
  times.done('folder');
  assert.deepEqual(times.fields, { program_ms: 0, folder_ms: 30, total_ms: 30 });
});

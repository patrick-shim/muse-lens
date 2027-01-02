// Every request that a screen sends gets through to the app. One that was forgotten looked like a
// button that does nothing.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { KINDS, parseCommand } from '../out/test/commands.mjs';

const windows = [{ from: 600, to: 780 }];
/** One of each kind, and of each set of keys. */
const RIGHT = [
  ...['pause', 'stop', 'resume', 'collect', 'cancel-wait', 'open-instagram', 'close-instagram', 'dismiss', 'files-seen', 'enroll-stop', 'all-profiles', 'retry', 'check-connection'].map((type) => ({ type })),
  ...['update-now', 'update-look', 'report', 'caption-check', 'caption-refresh', 'photo-trial-stop', 'switch-account', 'caption-setup'].map((type) => ({ type })),
  ...['auto-resume', 'notify', 'ticker', 'start-minimized', 'detailed-tracing', 'hours'].flatMap((type) => [{ type, on: true }, { type, on: false }]),
  ...['select-profile', 'switch-profile'].map((type) => ({ type, name: 'demo_haru' })),
  { type: 'collect-chosen', names: ['demo_haru', 'demo_jiwoo'] },
  { type: 'collect-chosen', names: ['demo_haru'], switch: true },
  { type: 'change-chosen', names: [], was: ['demo_haru'] },
  { type: 'schedule', names: [], every: 'week', set: 2, computer: '11111111-2222-4333-8444-555555555555', was: { names: ['demo_haru'], every: 'month' } },
  { type: 'theme', theme: 'dark' },
  { type: 'language', language: 'en' },
  { type: 'server-screen', screen: 'gallery' },
  { type: 'auto-minimize', minutes: 0 },
  { type: 'log-sending', on: false },
  { type: 'log-sending', on: true, level: 'debug', keep_mb: 50 },
  { type: 'caption-setup', model: 'demo:8b' },
  { type: 'caption-remove', slot: 2 },
  { type: 'caption-limit', seconds: null },
  { type: 'caption-limit', seconds: 300 },
  { type: 'caption-save', slot: 0, address: 'http://10.0.0.2:11434', model: 'demo:8b' },
  { type: 'caption-choice', mode: 'auto', order: [] },
  { type: 'caption-choice', mode: 'chosen', order: [3, 0] },
  { type: 'caption-retry', photos: null },
  { type: 'caption-retry', photos: [7] },
  { type: 'caption-accept', address: 'http://10.0.0.2:11434', model: 'demo:8b' },
  { type: 'caption-decline', address: 'http://10.0.0.2:11434' },
  { type: 'caption-name', address: 'http://10.0.0.2:11434', name: '' },
  { type: 'computer-name', name: '거실 Mac' },
  { type: 'disconnect' },
  { type: 'order-computer', computer: '11111111-2222-4333-8444-555555555555', order: 'pause' },
  { type: 'photo-choice', choice: 'person' },
  { type: 'photo-choice', choice: 'any_trace', from: 0.2 },
  { type: 'speed', speed: 'slow' },
  { type: 'hours', on: true, windows },
  { type: 'day-limit', until: 'end' },
  { type: 'count-anew' },
  { type: 'begin-now' },
  { type: 'schedule', names: ['demo_haru', 'demo_jiwoo'], every: 'month', take: ['demo_haru'] },
  { type: 'schedule', names: [], every: 'two_weeks' },
  { type: 'schedule', names: ['demo_haru'], every: 'week', set: 3 },
  { type: 'schedule-left', computer: '11111111-2222-4333-8444-555555555555', set: 2, take: true },
  { type: 'free', until: 'once' },
  { type: 'free', until: 1_800_000_000_000 },
  { type: 'photo-trial', count: 3000 },
  { type: 'enroll', code: 'http://10.0.0.2:8081', computer: 'Mac' },
];

test('every kind of request gets through, and nothing beside what it needs', () => {
  assert.deepEqual([...new Set(RIGHT.map(({ type }) => type))].sort(), [...KINDS].sort());
  for (const right of RIGHT) {
    assert.deepEqual(parseCommand(right), right);
    assert.equal(parseCommand({ ...right, more: 1 }), undefined, right.type);
    for (const key of Object.keys(right).filter((key) => key !== 'type')) assert.equal(parseCommand({ ...right, [key]: {} }), undefined, `${right.type}: ${key}`);
  }
  for (const wrong of [undefined, null, [], 'pause', {}, { type: 'constructor' }, { type: 'image' }, { type: ['pause'] }]) assert.equal(parseCommand(wrong), undefined);
});

test('what the screens send is among them, with the same keys', () => {
  const folder = new URL('../src/renderer/', import.meta.url);
  const shape = (type, keys) => [type, ...keys.sort()].join(' ');
  const known = new Set(RIGHT.map(({ type, ...rest }) => shape(type, Object.keys(rest))));
  let sent = 0;
  for (const file of readdirSync(folder, { recursive: true }).filter((name) => /\.tsx?$/.test(name))) {
    // As far as the end of the object, whatever stands inside of it.
    for (const [, type, rest] of readFileSync(new URL(file.replaceAll('\\', '/'), folder), 'utf8').matchAll(/\{ type: '([a-z-]+)'((?:[^{}]|\{[^{}]*\})*)\}/g)) {
      const keys = [...rest.replace(/\([^()]*\)|\[[^[\]]*\]|'[^']*'/g, '').matchAll(/, (\w+)/g)].map(([, key]) => key);
      assert.ok(known.has(shape(type, keys)), `${file} sends { ${shape(type, keys)} }`);
      sent += 1;
    }
  }
  assert.ok(sent > 40, `only ${sent} were found`);
});

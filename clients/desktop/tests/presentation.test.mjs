import { test } from 'node:test';
import assert from 'node:assert/strict';
import { byStanding, iconForm, keepsAwake, menuEntries, longRuns, plainSentence, progressShare, sentence } from '../out/test/presentation.mjs';
const longRunEnded = (...views) => longRuns()(...views);
import { parseCommand } from '../out/test/commands.mjs';
import { iconPixels } from '../out/test/icons.mjs';
import { viewFromState } from '../out/test/engine-view.mjs';
import * as host from './fixtures/host.mjs';

const base = viewFromState(host.state());
const at = (run, more = {}) => ({ ...base, ...more, run: { postsDone: 3, postsTotal: 40, profile: 'demo_haru', folder: '하루', ...run } });
const STATES = [
  at({ state: 'idle' }), at({ state: 'working' }), at({ state: 'paused' }), at({ state: 'done' }),
  at({ state: 'waiting', situation: 'too_many_requests', until: Date.now() + 3_600_000 }),
  at({ state: 'waiting', situation: 'storage_away' }),
  at({ state: 'needs_you', situation: 'sign_in' }),
];

test('the menu bar, the area beside the clock and longRunEndeds name nobody', () => {
  for (const view of STATES) {
    const shown = [plainSentence(view), ...menuEntries(view).map((e) => e.label), ...Object.values(longRunEnded(STATES[1], view) ?? {})].join('\n');
    assert.doesNotMatch(shown, /demo_haru|하루/);
  }
  assert.equal(plainSentence(STATES[1]), '포스트 3/40');
});

test('profiles are told apart by how they stand', () => {
  const names = (list) => list.map((c) => c.name);
  const { stopped, left, received } = byStanding([
    { name: '' }, { name: 'old', lastCheck: 1 }, { name: 'none' }, { name: 'again', lastCheck: 5, stopped: true }, { name: 'new', lastCheck: 9 },
  ]);
  assert.deepEqual([stopped, left, received].map(names), [['again'], ['none'], ['new', 'old']]);
});

test('the menu has at most eight entries, starts with a sentence and never shows a code', () => {
  for (const view of STATES) {
    const entries = menuEntries(view);
    assert.ok(entries.length <= 8, `${view.run.state}: ${entries.length}`);
    assert.equal(entries[0].action, undefined);
    for (const { label } of entries) assert.doesNotMatch(label.replace('demo_haru', ''), /[a-z]+_[a-z]+/);
    const actions = entries.map((e) => e.action);
    assert.equal(actions.includes('cancel-wait'), view.run.state === 'waiting');
    assert.equal(actions.includes('collect'), ['idle', 'done'].includes(view.run.state));
    assert.equal(actions.at(-1), 'quit');
  }
  assert.match(sentence(STATES[1]), /^demo_haru \(하루\) 포스트 3\/40$/);
  const until = Date.now() + 60_000;
  assert.match(sentence(at({ state: 'working', pause: { situation: 'pace', from: 0, until } })), /^쉬는 중, .*에 이어서 합니다$/);
  assert.match(sentence(at({ state: 'working', pause: { situation: 'pace', from: 0, until, turn: true } })), /^다른 컴퓨터 차례, 이르면 .*에 이어서 합니다$/);
});

test('the four forms of the icon differ in shape', () => {
  assert.deepEqual(new Set(STATES.map((v) => iconForm(v.run))), new Set(['idle', 'working', 'waiting', 'needs-you']));
  for (const template of [true, false])
    for (const size of [16, 24, 48]) {
      const shapes = ['idle', 'working', 'waiting', 'needs-you'].map((form) => {
        const pixels = iconPixels(form, size, template);
        assert.equal(pixels.length, size * size * 4);
        // The shape alone: alpha of the template, the white parts of the colored one.
        return Array.from({ length: size * size }, (_, i) =>
          (template ? pixels[i * 4 + 3] > 127 : pixels[i * 4] > 230 && pixels[i * 4 + 1] > 230 && pixels[i * 4 + 2] > 230) ? 1 : 0,
        ).join('');
      });
      assert.equal(new Set(shapes).size, 4, `${size} ${template}`);
      for (const shape of shapes) assert.ok(shape.includes('1'));
    }
});

test('the Dock and taskbar bar', () => {
  assert.equal(progressShare({ state: 'idle' }), -1);
  assert.equal(progressShare({ state: 'working', postsDone: 1 }), 2);
  assert.equal(progressShare({ state: 'paused', postsDone: 10, postsTotal: 40 }), 0.25);
});

test('the end of a long run is told', () => {
  const [idle, working, paused, done, , , needs] = STATES;
  assert.equal(longRunEnded(working, paused), undefined);
  assert.equal(longRunEnded(working, needs), undefined);
  const long = at({ state: 'working', startedAt: 0 });
  assert.ok(longRunEnded(long, done, 11 * 60_000));
  assert.equal(longRunEnded(long, done, 9 * 60_000), undefined);
  assert.equal(longRunEnded(idle, done), undefined);
});

test('the time of several profiles in turn counts as one run', () => {
  const [idle, working, , done] = STATES;
  const minutes = (count) => count * 60_000;
  const one = (startedAt) => ({ ...working, run: { ...working.run, startedAt } });
  const look = longRuns();
  look(idle, one(0), 0);
  look(one(0), one(minutes(7)), minutes(7));
  assert.ok(look(one(minutes(7)), done, minutes(12)), 'five minutes of the last one and seven before');
  look(done, one(minutes(20)), minutes(20));
  assert.equal(look(one(minutes(20)), done, minutes(25)), undefined, 'the next run begins from nothing');
});

test('requests of the screen are checked before the app sees them', () => {
  assert.deepEqual(parseCommand({ type: 'pause' }), { type: 'pause' });
  assert.deepEqual(parseCommand({ type: 'theme', theme: 'dark' }), { type: 'theme', theme: 'dark' });
  for (const bad of [
    null, 'pause', [], {}, { type: 'quit' }, { type: 'pause', extra: 1 }, { type: 'theme', theme: 'red' },
    { type: 'select-profile', name: '' }, { type: 'caption-limit', seconds: 0 }, { type: 'caption-limit', seconds: Infinity },
  ])
    assert.equal(parseCommand(bad), undefined, JSON.stringify(bad));
});

test('the computer may sleep while a run only waits', () => {
  for (const state of ['waiting', 'paused', 'needs_you', 'done', 'idle']) assert.equal(keepsAwake({ run: { state } }), false, state);
  assert.equal(keepsAwake({ run: { state: 'working' } }), true);
  assert.equal(keepsAwake({ run: { state: 'idle' }, trial: { state: 'looking' } }), true);
});

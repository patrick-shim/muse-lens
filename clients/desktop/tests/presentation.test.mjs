import { test } from 'node:test';
import assert from 'node:assert/strict';
import { iconForm, menuEntries, notification, progressShare, sentence } from '../out/test/presentation.mjs';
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

test('notifications only when the owner has to act or a long run ended', () => {
  const [idle, working, paused, done, waiting, , needs] = STATES;
  assert.equal(notification(working, paused), undefined);
  assert.equal(notification(working, waiting), undefined);
  assert.ok(notification(working, needs));
  assert.equal(notification(needs, needs), undefined);
  const long = at({ state: 'working', startedAt: 0 });
  assert.ok(notification(long, done, 11 * 60_000));
  assert.equal(notification(long, done, 9 * 60_000), undefined);
  assert.equal(notification(idle, done), undefined);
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

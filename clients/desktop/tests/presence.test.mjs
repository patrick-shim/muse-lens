// When the window goes down by itself, with a window and a clock of the test.
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { test } from 'node:test';
import { Presence } from '../out/test/presence.mjs';

const MINUTE = 60_000;
class Pretended extends EventEmitter {
  shown = false; covered = false; small = false; full = false; free = true; calls = [];
  isDestroyed = () => false;
  isVisible = () => this.shown && !this.covered;
  isMinimized = () => this.small;
  isFullScreen = () => this.full;
  isEnabled = () => this.free;
  setThumbnailClip = (clip) => (this.clip = clip);
  focus = () => this.emit('focus');
  show() { this.calls.push('show'); this.shown = true; this.emit('show'); }
  hide() { this.calls.push('hide'); this.shown = false; this.emit('hide'); }
  minimize() { this.calls.push('minimize'); this.shown = this.small = true; this.emit('minimize'); }
  restore() { this.calls.push('restore'); this.small = false; this.emit('restore'); }
  setFullScreen(on) { setTimeout(() => { this.full = on; this.emit('leave-full-screen'); }, 700); }
}
function begin(t, platform = 'darwin', now = {}) {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1_000_000 });
  const window = new Pretended();
  const facts = { minutes: 1, signingIn: false, ...now };
  const why = [];
  const presence = new Presence(window, { platform, minutes: () => facts.minutes, signingIn: () => facts.signingIn, putAway: (w) => why.push(w) });
  return { window, facts, why, presence, pass: (ms) => t.mock.timers.tick(ms) };
}

test('it goes down just after a minute, whatever the app does meanwhile', (t) => {
  const { window, presence, why, pass } = begin(t);
  presence.open();
  presence.input({ type: 'mouseMove', x: 5, y: 5, globalX: 50, globalY: 50 });
  for (let i = 0; i < 59; i++) {
    pass(1000);
    // The pointer rests while the window below it is drawn and moved, and other windows cover it.
    presence.input({ type: 'mouseMove', x: 5 + i, y: 5, globalX: 50, globalY: 50 });
    presence.input({ type: 'mouseEnter' });
    for (const event of ['move', 'moved', 'resize', 'hide', 'show', 'blur'].filter((name) => !name.endsWith('ed'))) window.emit(event);
  }
  pass(999);
  assert.ok(presence.visible);
  pass(1);
  assert.ok(!presence.visible);
  assert.deepEqual(why, ['unused']);
  pass(60 * MINUTE);
  assert.deepEqual(window.calls, ['show', 'hide'], 'nothing brings it back');
});

test('it knows how long nobody used it', (t) => {
  const { presence, pass } = begin(t);
  presence.open();
  pass(20_000);
  assert.equal(presence.unused, 20_000);
  presence.input({ type: 'mouseDown' });
  pass(20_000);
  assert.equal(presence.unused, 0, 'the owner holds it');
  presence.input({ type: 'mouseUp' });
  assert.equal(presence.unused, 0);
});

test('a window that others cover goes down as well, and to be seen again is no use of it', (t) => {
  for (const uncovered of [false, true]) {
    const { window, presence, pass } = begin(t);
    presence.open();
    pass(20_000);
    window.covered = true;
    window.emit('hide');
    assert.ok(presence.isOpen && !presence.visible);
    pass(20_000);
    if (uncovered) {
      window.covered = false;
      window.emit('show');
    }
    pass(19_999);
    assert.ok(presence.isOpen);
    pass(1);
    assert.ok(!presence.isOpen);
    assert.deepEqual(window.calls, ['show', 'hide']);
    t.mock.timers.reset();
  }
});

test('every use begins the minute anew', (t) => {
  const { presence, pass } = begin(t);
  presence.open();
  for (const [i, use] of [{ type: 'mouseWheel' }, { type: 'keyDown' }, { type: 'char' }, { type: 'mouseMove', globalX: 9, globalY: 9 }].entries()) {
    pass(MINUTE - 1);
    presence.input(use);
    assert.ok(presence.visible, String(i));
  }
  pass(MINUTE - 1);
  assert.ok(presence.visible);
  pass(1);
  assert.ok(!presence.visible);
});

test('the time stands still while the owner holds a button or answers a question', (t) => {
  const { window, presence, pass } = begin(t);
  presence.open();
  for (const [hold, release] of [
    [() => presence.input({ type: 'mouseDown' }), () => presence.input({ type: 'mouseUp' })],
    [() => window.emit('sheet-begin'), () => window.emit('sheet-end')],
    // Let go outside, where nobody tells it.
    [() => presence.input({ type: 'mouseDown' }), () => presence.input({ type: 'mouseMove', globalX: 1, globalY: 1, modifiers: [] })],
  ]) {
    pass(30_000);
    hold();
    pass(3 * MINUTE);
    assert.ok(presence.visible);
    release();
    pass(MINUTE - 1);
    assert.ok(presence.visible);
    presence.use();
  }
  presence.input({ type: 'mouseDown' });
  pass(7 * MINUTE);
  assert.ok(!presence.visible, 'a drag whose end is lost does not hold it for ever');
});

// What the systems tell of a drag. macOS tells the start of a move once, and may not tell an end.
const DRAGS = {
  'a move on macOS': ['darwin', (window, step) => { if (step === 0) window.emit('will-move'); window.emit('move'); window.emit('moved'); }],
  'a new size on macOS whose end is told': ['darwin', (window) => { window.emit('will-resize'); window.emit('resize'); }, 'resized'],
  'a new size on macOS whose end is not told': ['darwin', (window) => { window.emit('will-resize'); window.emit('resize'); }],
  'a move on Windows': ['win32', (window) => { window.emit('will-move'); window.emit('move'); }, 'moved'],
  'a new size on Windows whose end is not told': ['win32', (window) => { window.emit('will-resize'); window.emit('resize'); }],
};
for (const [name, [platform, drag, end]] of Object.entries(DRAGS))
  test(`${name}: it stays as long as it lasts, and goes down a minute later`, (t) => {
    const { window, presence, pass } = begin(t, platform);
    presence.open();
    // The page hears of the button, but not that it was let go.
    presence.input({ type: 'mouseDown' });
    for (let step = 0; step < 15; step++) {
      drag(window, step);
      // Also held still for a while on the way.
      pass(step % 5 ? 1000 : 50_000);
      assert.ok(presence.isOpen, `step ${step}`);
    }
    drag(window, 15);
    if (end) window.emit(end);
    pass(MINUTE - 1);
    assert.ok(presence.isOpen);
    pass(1);
    assert.ok(!presence.isOpen);
  });

test('it stays for a sign-in, a question of the system and when the owner wants it to', (t) => {
  const { window, facts, presence, pass } = begin(t, 'win32', { signingIn: true });
  presence.open();
  pass(9 * MINUTE);
  assert.ok(presence.visible);
  window.free = false;
  pass(2 * MINUTE);
  assert.ok(presence.visible);
  window.free = true;
  pass(5_000);
  assert.ok(!presence.visible);
  Object.assign(facts, { signingIn: false, minutes: 0 });
  presence.open();
  pass(60 * MINUTE);
  assert.ok(presence.visible);
  facts.minutes = 3;
  presence.use();
  presence.look();
  pass(3 * MINUTE);
  assert.ok(!presence.visible);
});

test('it starts away without having been seen, and opens for the owner', async (t) => {
  for (const [platform, calls] of [['darwin', ['hide']], ['win32', ['minimize', 'hide', 'minimize']]]) {
    const { window, presence } = begin(t, platform);
    presence.putAway('command');
    assert.deepEqual(window.calls, calls);
    assert.ok(!presence.visible);
    let opened = false;
    void presence.opened().then(() => (opened = true));
    presence.open();
    await Promise.resolve();
    assert.ok(presence.visible && opened);
    // What the system would show of it, and the button of the window itself.
    window.minimize();
    assert.ok(platform === 'darwin' ? !window.shown : window.small);
    t.mock.timers.reset();
  }
});

test('a full screen window of macOS leaves that first', (t) => {
  const { window, presence, pass } = begin(t);
  presence.open();
  window.full = true;
  pass(MINUTE);
  assert.deepEqual(window.calls, ['show']);
  pass(700);
  assert.deepEqual(window.calls, ['show', 'hide']);
});

// The real app with its real window and clock: it starts without the window, and an open one goes
// down after a minute while a page scrolls and is clicked by the program, but not while the
// owner drags. Both apps run at once, so this takes a little more than a minute.
// `node tests/presence.mjs`. On Linux under a window manager.
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { launch } from './fixtures/electron.mjs';
import { dataFolder } from './fixtures/data-folder.mjs';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';

// Without the \ at its end, which on Windows would hide the quote that Playwright puts behind it.
const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
async function run(check) {
  const { around, data, remove } = await dataFolder();
  const app = await launch({
    args: [...(process.platform === 'linux' ? ['--no-sandbox'] : []), root, '--hidden'],
    env: { ...process.env, MUSELENS_DATA: data, MUSELENS_HELPERS: process.env.MUSELENS_HELPERS ?? join(around, 'no-helpers'), MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources') },
  });
  const own = (body) => app.evaluate(({ BrowserWindow, screen }, body) => new Function('window', 'BrowserWindow', 'screen', body)(BrowserWindow.getAllWindows().find((w) => w.webContents.getURL().startsWith('app://')), BrowserWindow, screen), body);
  const open = () => own('return window.isVisible() && !window.isMinimized()');
  try {
    await (await app.firstWindow()).locator(FIRST_STEPS).waitFor();
    assert.equal(await open(), false, 'the window came up by itself');
    await app.evaluate(({ app }) => app.emit('activate'));
    const began = Date.now();
    while (!(await open())) {
      assert.ok(Date.now() - began < 10_000, 'the window did not open');
      await sleep(100);
    }
    await check(own, open, began);
  } finally {
    // Whatever failed, no window stays up.
    await own('window.minimize()').catch(() => {});
    await app.close().catch(() => {});
    await remove();
  }
}
const ended = await Promise.allSettled([
  run(async (own, open, began) => {
    await own(`
      const page = new BrowserWindow({ show: false, webPreferences: { offscreen: true } });
      void page.loadURL('data:text/html,<body style="height:9000px">');
      // The pointer rests where it is, and the window is drawn and changed below it.
      const { x: globalX, y: globalY } = screen.getCursorScreenPoint();
      globalThis.works = setInterval(() => {
        page.webContents.sendInputEvent({ type: 'mouseWheel', x: 9, y: 9, deltaY: -50 });
        page.webContents.sendInputEvent({ type: 'mouseMove', x: Math.round(Math.random() * 99), y: 9 });
        for (const type of ['mouseDown', 'mouseUp']) page.webContents.sendInputEvent({ type, x: 9, y: 9, button: 'left', clickCount: 1 });
        window.webContents.sendInputEvent({ type: 'mouseMove', x: 5, y: 5, globalX, globalY });
        const [width, height] = window.getSize();
        window.setSize(width + (height % 2 ? 1 : -1), height);
      }, 250)`);
    await sleep(57_000 - (Date.now() - began));
    assert.equal(await open(), true, 'it went down too early');
    while (await open()) {
      assert.ok(Date.now() - began < 63_000, 'what the app does itself kept the window open');
      await sleep(200);
    }
    console.log(`down after ${((Date.now() - began) / 1000).toFixed(1)} s of work`);
    await own('clearInterval(globalThis.works)');
  }),
  run(async (own, open, began) => {
    await own("window.webContents.sendInputEvent({ type: 'mouseDown', x: 300, y: 300, button: 'left', clickCount: 1 })");
    await sleep(68_000 - (Date.now() - began));
    assert.equal(await open(), true, 'it went down under the hand of the owner');
    await own("window.webContents.sendInputEvent({ type: 'mouseUp', x: 300, y: 300, button: 'left', clickCount: 1 })");
    await sleep(2_000);
    assert.equal(await open(), true, 'the minute did not begin anew');
    console.log('open while something was held');
  }),
]);
for (const one of ended) if (one.status === 'rejected') throw one.reason;
console.log('presence: ok');

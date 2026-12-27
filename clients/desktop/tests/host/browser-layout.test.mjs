import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { after, before, test } from 'node:test';
import { chmod, lstat, mkdir, mkdtemp, realpath, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { build } from 'esbuild';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-browser-layout-test-${randomUUID()}`;
let harness;
let BrowserHost;

class WebContents extends EventEmitter {
  stops = 0;
  destroyed = false;
  evaluate = () => Promise.resolve('ready');
  mainFrame = {
    executeJavaScript: (script, gesture) => this.evaluate(script, gesture),
    isDestroyed: () => false,
    detached: false,
  };
  setWindowOpenHandler() {}
  setBackgroundThrottling(value) {
    assert.equal(value, false);
  }
  getURL() {
    return 'https://www.instagram.com/fixture_owner/';
  }
  crashed = false;
  told = null;
  shown = false;
  /** As Electron, which ends the app for a view without a living page. */
  enableDeviceEmulation(told) {
    assert.ok(this.shown && !this.crashed);
    this.told = told;
  }
  disableDeviceEmulation() {
    assert.ok(this.shown && !this.crashed);
    this.told = null;
  }
  isCrashed() {
    return this.crashed;
  }
  /** A new address, which forgets the size that the page was told. */
  arrive() {
    this.shown = true;
    this.told = null;
    this.emit('did-navigate', {}, this.getURL(), 200);
  }
  zoom = 1;
  getZoomFactor() {
    return this.zoom;
  }
  setZoomFactor(zoom) {
    this.zoom = zoom;
  }
  isDestroyed() {
    return this.destroyed;
  }
  close() {
    this.destroyed = true;
  }
  stop() {
    this.stops++;
  }
}

class WebContentsView {
  webContents = new WebContents();
  bounds = { x: 0, y: 0, width: 0, height: 0 };
  boundsCalls = [];
  visible = false;
  setBounds(bounds) {
    this.bounds = { ...bounds };
    this.boundsCalls.push({ ...bounds });
  }
  getBounds() {
    return this.bounds;
  }
  setVisible(visible) {
    this.visible = visible;
  }
}

before(async () => {
  const parent = process.env['MUSELENS_BROWSER_LAYOUT_TEST_ROOT'] ?? homedir();
  if (process.env['MUSELENS_BROWSER_LAYOUT_TEST_ROOT'])
    await mkdir(parent, { mode: 0o700, recursive: true });
  harness = await realpath(await mkdtemp(join(parent, 'muselens-browser-layout-test-')));
  await chmod(harness, 0o700);
  globalThis[Symbol.for(stubKey)] = {
    WebContentsView,
    screen: { getDisplayMatching: () => ({ size: { width: 1920, height: 1080 } }) },
  };
  const outfile = join(harness, 'browser-layout.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents: "export { BrowserHost } from './src/host/browser.ts';",
      resolveDir: sourceRoot,
      sourcefile: 'browser-layout-test-entry.ts',
      loader: 'ts',
    },
    outfile,
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    logLevel: 'silent',
    plugins: [
      {
        name: 'scoped-browser-layout-electron-stub',
        setup(plugin) {
          plugin.onResolve({ filter: /^electron$/ }, () => ({
            path: 'electron',
            namespace: 'browser-layout-test',
          }));
          plugin.onLoad({ filter: /.*/, namespace: 'browser-layout-test' }, () => ({
            loader: 'js',
            contents: `export const { WebContentsView, screen } = globalThis[Symbol.for(${JSON.stringify(stubKey)})];`,
          }));
        },
      },
    ],
  });
  assert.equal(compiled.warnings.length, 0);
  ({ BrowserHost } = await import(pathToFileURL(outfile).href));
});

after(async () => {
  delete globalThis[Symbol.for(stubKey)];
  if (harness) {
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(lstat(harness), { code: 'ENOENT' });
  }
});

function fixture(first = {}) {
  const window = {
    minimized: false,
    bounds: { x: 0, y: 0, width: 1320, height: 960 },
    contentView: {
      children: [],
      addChildView(view) {
        this.children.push(view);
      },
      removeChildView(view) {
        this.children = this.children.filter((child) => child !== view);
      },
    },
    ...first,
    isDestroyed: () => false,
    isMinimized() {
      return this.minimized;
    },
    getContentBounds() {
      return { ...this.bounds };
    },
    getNormalBounds: () => ({ x: 0, y: 0, width: 1336, height: 999 }),
  };
  const session = new EventEmitter();
  session.setPermissionRequestHandler = () => {};
  session.setPermissionCheckHandler = () => {};
  session.setDevicePermissionHandler = () => {};
  session.setDisplayMediaRequestHandler = () => {};
  const browser = new BrowserHost(window, session, () => {});
  const view = window.contentView.children[0];
  const contents = browser.contents;
  const preserved = () => {
    assert.equal(window.contentView.children.length, 1);
    assert.equal(window.contentView.children[0], view);
    assert.equal(browser.contents, contents);
  };
  return { window, browser, view, preserved };
}

test('fresh visible viewport applies while minimized without a restore or another report', () => {
  const { window, browser, view, preserved } = fixture();
  const initialBounds = { ...view.bounds };
  const firstViewport = { x: 274, y: 198, width: 980, height: 650, visible: true };
  assert.notDeepEqual(initialBounds, {
    x: firstViewport.x,
    y: firstViewport.y,
    width: firstViewport.width,
    height: firstViewport.height,
  });
  assert.equal(view.boundsCalls.length, 1);

  window.minimized = true;
  browser.layout();
  browser.setViewport(firstViewport);
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.boundsCalls.length, 2, 'fresh validated geometry applies while minimized');
  preserved();

  // Main's restore handler only calls layout: no resize or second viewport report.
  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.boundsCalls.length, 3);
  assert.equal(view.visible, true);
  preserved();
});

test('a replacement view receives clipped positive bounds once while minimized', async () => {
  const { window, browser, view } = fixture();
  const oldContents = browser.contents;
  window.minimized = true;
  browser.setViewport({ x: 20, y: 30, width: 620, height: 700, visible: true });
  window.bounds = { x: 0, y: 0, width: 660, height: 652 };
  browser.beginInvocation();
  const invoke = (op, args, generation) =>
    browser.handle(
      { v: 1, type: 'request', id: generation, generation, op, args, timeout: 1 },
      new AbortController().signal,
    );
  assert.equal(await invoke('begin', { profile: 'fixture_owner' }, 1), 'ready');
  assert.equal(await invoke('replace', { previous_generation: 1 }, 2), 'replaced');
  const replacement = window.contentView.children[0];
  assert.equal(window.contentView.children.length, 1);
  assert.notEqual(replacement, view);
  assert.equal(oldContents.isDestroyed(), true);
  assert.deepEqual(replacement.bounds, { x: 20, y: 30, width: 620, height: 622 });
  assert.equal(replacement.boundsCalls.length, 1);
  browser.setViewport({ x: 10, y: 10, width: 400, height: 300, visible: true });
  assert.equal(
    replacement.boundsCalls.length,
    2,
    'an initialized minimized view accepts fresh validated geometry',
  );
  assert.deepEqual(replacement.bounds, { x: 10, y: 10, width: 400, height: 300 });
  window.minimized = false;
  browser.layout();
  assert.deepEqual(replacement.bounds, { x: 10, y: 10, width: 400, height: 300 });
  browser.dispose();
});

test('a minimized window that has no size keeps the page and its replacement at their size', async () => {
  // As Windows tells it.
  const none = { x: -21333, y: -21333, width: 0, height: 0 };
  const slot = { x: 20, y: 30, width: 620, height: 700 };
  const { window, browser, view } = fixture();
  browser.setViewport({ ...slot, visible: true });
  window.minimized = true;
  window.bounds = none;
  browser.layout();
  assert.deepEqual([view.bounds, view.visible], [slot, true]);
  assert.equal(browser.setViewport({ ...slot, width: 600, visible: true }), true);
  browser.beginInvocation();
  const invoke = (op, args, generation) =>
    browser.handle({ v: 1, type: 'request', id: generation, generation, op, args, timeout: 1 }, new AbortController().signal);
  await invoke('begin', { profile: 'fixture_owner' }, 1);
  await invoke('replace', { previous_generation: 1 }, 2);
  const replacement = window.contentView.children[0];
  assert.notEqual(replacement, view);
  assert.deepEqual([replacement.bounds, replacement.visible], [{ ...slot, width: 600 }, true]);

  // The page of the replacement is told its size, at every address, until the window is back.
  const page = replacement.webContents;
  for (let address = 0; address < 2; address++) {
    page.arrive();
    assert.deepEqual(page.told, {
      screenPosition: 'desktop',
      screenSize: { width: 1920, height: 1080 },
      viewPosition: { x: 20, y: 30 },
      deviceScaleFactor: 0,
      viewSize: { width: 600, height: 700 },
      scale: 1,
    });
  }
  browser.setViewport({ ...slot, width: 500, visible: true });
  assert.equal(page.told.viewSize.width, 500);
  page.crashed = true;
  browser.layout();
  page.crashed = false;
  window.minimized = false;
  window.bounds = { x: 0, y: 0, width: 1320, height: 960 };
  browser.layout();
  assert.equal(page.told, null);
  browser.dispose();

  // An app that began minimized.
  const early = fixture({ minimized: true, bounds: none });
  assert.ok(early.view.bounds.width > 0 && early.view.bounds.height > 0);
  early.browser.dispose();
});

test('minimized invalid and hidden reports preserve the last validated visible geometry', () => {
  const { window, browser, view, preserved } = fixture();
  const valid = { x: 260, y: 180, width: 1000, height: 700, visible: true };
  browser.setViewport(valid);
  const bounds = { ...view.bounds };
  const calls = view.boundsCalls.length;
  window.minimized = true;
  for (const change of [
    { x: -1 },
    { y: -1 },
    { width: 0 },
    { height: 0 },
    { x: Number.NaN },
    { y: Number.POSITIVE_INFINITY },
    { width: Number.POSITIVE_INFINITY },
    { height: Number.NaN },
    { visible: 'true' },
  ]) {
    assert.throws(
      () => browser.setViewport({ ...valid, ...change }),
      (error) => error.code === 'protocol',
    );
  }
  for (const stale of [{ width: 1063 }, { height: 783 }])
    assert.equal(browser.setViewport({ ...valid, ...stale }), false);
  browser.setViewport({ x: 20, y: 30, width: 200, height: 100, visible: false });
  assert.deepEqual(view.bounds, bounds);
  assert.equal(view.boundsCalls.length, calls);
  assert.equal(view.visible, false);
  preserved();

  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, bounds);
  assert.equal(view.visible, false);
  preserved();
});

test('resize intersects pending owned work and recovers from stale viewport reports', async () => {
  const { window, browser, view, preserved } = fixture();
  const contents = browser.contents;
  const frame = contents.mainFrame;
  const wide = { x: 274, y: 198, width: 980, height: 650, visible: true };
  browser.setViewport(wide);
  browser.beginInvocation();
  const controller = new AbortController();
  let id = 0;
  const invoke = (op, args = {}) =>
    browser.handle(
      {
        v: 1,
        type: 'request',
        id: ++id,
        generation: 1,
        op,
        args,
        timeout: 1,
      },
      controller.signal,
    );
  assert.equal(await invoke('begin', { profile: 'fixture_owner' }), 'ready');
  const ownership = [browser.generation, browser.document, browser.invocation];
  let finish;
  contents.evaluate = (script, gesture) => {
    assert.equal(gesture, false);
    assert.ok(script.includes('scrollBy(0, 100)'));
    return new Promise((resolve) => {
      finish = resolve;
    });
  };
  const work = invoke('evaluate', { script: 'scrollBy(0, 100); "scrolled"' });
  try {
    window.bounds = { x: 0, y: 0, width: 660, height: 652 };
    browser.layout();
    const clipped = { x: 274, y: 198, width: 386, height: 454 };
    assert.deepEqual(view.bounds, clipped);
    assert.equal(view.visible, true);
    assert.equal(browser.setViewport(wide), false);
    assert.deepEqual(view.bounds, clipped);
    assert.equal(browser.setViewport({ ...wide, visible: false }), true);
    assert.equal(view.visible, false, 'stale hide must not leave the native view over an overlay');
    assert.throws(
      () => browser.setViewport({ ...wide, width: Number.NaN, visible: false }),
      (error) => error.code === 'protocol',
    );

    const fresh = { x: 20, y: 300, width: 620, height: 300, visible: true };
    window.minimized = true;
    assert.equal(browser.setViewport(fresh), true);
    assert.deepEqual(view.bounds, { x: 20, y: 300, width: 620, height: 300 });
    assert.equal(view.visible, true);
    window.minimized = false;
    window.bounds = { x: 0, y: 0, width: 10, height: 10 };
    browser.layout();
    assert.equal(view.visible, false, 'a disjoint desired viewport has no drawable intersection');
    window.bounds = { x: 0, y: 0, width: 660, height: 652 };
    browser.layout();
    assert.deepEqual(view.bounds, { x: 20, y: 300, width: 620, height: 300 });
    assert.equal(view.visible, true, 'interim clipping must not replace the desired cache');
    preserved();
    assert.equal(contents.mainFrame, frame);
    assert.deepEqual([browser.generation, browser.document, browser.invocation], ownership);
    assert.equal(contents.stops, 1);
    assert.equal(controller.signal.aborted, false);
  } finally {
    finish('scrolled');
    assert.equal(await work, 'scrolled');
    assert.equal(await invoke('close'), 'closed');
  }
});

test('resize retains the first minimized desired viewport through shrink restore and growth', () => {
  const { window, browser, view, preserved } = fixture();
  const calls = view.boundsCalls.length;
  const desired = { x: 274, y: 198, width: 980, height: 650, visible: true };
  window.minimized = true;
  assert.equal(browser.setViewport(desired), true);
  window.bounds = { x: 0, y: 0, width: 660, height: 652 };
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.boundsCalls.length, calls + 1);
  assert.equal(browser.setViewport(desired), false);
  assert.throws(
    () => browser.setViewport({ ...desired, width: Number.NaN }),
    (error) => error.code === 'protocol',
  );
  assert.equal(view.boundsCalls.length, calls + 1);

  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 386, height: 454 });
  window.bounds = { x: 0, y: 0, width: 1320, height: 960 };
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.visible, true);
  preserved();
});

test('a low place shows more of the page while it is only watched, and none is made small to sign in', () => {
  const { browser, view } = fixture();
  browser.setViewport({ x: 10, y: 10, width: 900, height: 420, visible: true });
  browser.setHandsOn(false);
  const watched = view.webContents.zoom;
  assert.ok(watched >= 0.5 && watched < 1, String(watched));
  browser.setHandsOn(true);
  assert.equal(view.webContents.zoom, 1);
  browser.setHandsOn(false);
  assert.equal(view.webContents.zoom, watched);
});

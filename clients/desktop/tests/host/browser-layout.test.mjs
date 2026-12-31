import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { after, before, test } from 'node:test';
import { chmod, lstat, mkdir, mkdtemp, realpath, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { build } from 'esbuild';
import { bar, pagesOf, ready } from './pages.mjs';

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
  /** What the page was told over its line. */
  told = [];
  debugger = Object.assign(new EventEmitter(), {
    attached: false,
    isAttached() {
      return this.attached;
    },
    attach() {
      this.attached = true;
    },
    detach() {
      this.attached = false;
    },
    sendCommand: async (method, words) => void (method === 'Emulation.setDeviceMetricsOverride' && this.told.push(words)),
  });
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
  setBorderRadius() {}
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
    ...pagesOf(WebContents),
  };
  const outfile = join(harness, 'browser-layout.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents: "export { BrowserHost } from './src/host/browser/browser.ts';",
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
            contents: `export const { BrowserWindow, WebContentsView, screen } = globalThis[Symbol.for(${JSON.stringify(stubKey)})];`,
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

function fixture(first = {}, picture) {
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
    getBounds: () => ({ x: 0, y: 0, width: 1336, height: 999 }),
    isVisible: () => true,
    getNormalBounds: () => ({ x: 0, y: 0, width: 1336, height: 999 }),
  };
  const session = new EventEmitter();
  session.setPermissionRequestHandler = () => {};
  session.setPermissionCheckHandler = () => {};
  session.setDevicePermissionHandler = () => {};
  session.setDisplayMediaRequestHandler = () => {};
  const browser = new BrowserHost(window, session, () => {}, undefined, undefined, picture);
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

  window.minimized = true;
  browser.layout();
  browser.setViewport(firstViewport);
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  preserved();

  // Main's restore handler only calls layout: no resize or second viewport report.
  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.visible, true);
  preserved();
});

test('the page of the work is drawn outside the window, at the size and sharpness it had there', async () => {
  const slot = { x: 20, y: 30, width: 620, height: 700 };
  const { window, browser, view } = fixture();
  browser.setViewport({ ...slot, visible: true });
  browser.beginInvocation();
  const invoke = (op, args, generation) =>
    browser.handle({ v: 1, type: 'request', id: generation, generation, op, args, timeout: 1 }, new AbortController().signal);
  await invoke('begin', { profile: 'fixture_owner' }, 1);
  assert.equal(view.webContents.isDestroyed(), true);
  assert.deepEqual(window.contentView.children, []);
  const first = browser.contents.window;
  const { show, width, height, webPreferences } = first.options;
  assert.deepEqual([show, width, height, webPreferences.offscreen, webPreferences.sandbox], [false, 620, 700, { deviceScaleFactor: 1.5 }, true]);
  await ready();
  // The real screen of the computer, and the place that the page has on it. Its size too: a window can be a dot larger.
  const place = (x, y) => ({ width: 620, height: 700, deviceScaleFactor: 0, mobile: false, screenWidth: 1920, screenHeight: 1080, positionX: x, positionY: y });
  assert.deepEqual(browser.contents.told, [place(20, 30)]);
  // The window may stand half beside the screen, and Chromium takes no such place.
  const { bounds } = window;
  window.bounds = { ...bounds, x: -300 };
  browser.setViewport({ ...slot, y: 31, visible: true });
  assert.deepEqual(browser.contents.told.at(-1), place(0, 31));
  window.bounds = bounds;
  browser.setViewport({ ...slot, visible: true });

  // Windows gives a minimized window no size. The page keeps its own, and takes a new one.
  window.minimized = true;
  window.bounds = { x: -21333, y: -21333, width: 0, height: 0 };
  browser.layout();
  assert.deepEqual(first.sizes, []);
  assert.equal(browser.setViewport({ ...slot, width: 600, visible: true }), true);
  assert.deepEqual(first.sizes, [[600, 700]]);
  assert.equal(browser.contents.told.at(-1).width, 600);
  browser.setViewport({ ...slot, visible: false });
  assert.deepEqual(first.sizes, [[600, 700]]);
  assert.equal(browser.contents.window, first);

  // So does the page that takes its place.
  await invoke('replace', { previous_generation: 1 }, 2);
  assert.equal(first.isDestroyed(), true);
  const second = browser.contents.window;
  assert.deepEqual([second.options.width, second.options.height], [600, 700]);
  browser.dispose();
  assert.equal(second.isDestroyed(), true);
});

test('a run is told of a page that has opened nothing yet, so that it does not read it', async () => {
  const begun = async (url, loading = false) => {
    const { browser } = fixture();
    browser.beginInvocation();
    await ready();
    Object.assign(browser.contents, { getURL: () => url, isCrashed: () => false, isLoadingMainFrame: () => loading });
    const reply = await browser.handle({ v: 1, type: 'request', id: 1, generation: 1, op: 'begin', args: { profile: 'fixture_owner' }, timeout: 1 }, new AbortController().signal);
    browser.dispose();
    return reply;
  };
  assert.equal(await begun('about:blank'), 'blank');
  assert.equal(await begun(''), 'blank');
  assert.equal(await begun('https://www.instagram.com/fixture_owner/'), 'ready');
  assert.equal(await begun('', true), 'ready', 'an address is on its way');
});

test('a page that the owner has to use opens in the window, once the work has ended', async () => {
  const { window, browser } = fixture();
  browser.setHandsOn(false);
  browser.beginInvocation();
  await browser.handle({ v: 1, type: 'request', id: 1, generation: 1, op: 'begin', args: { profile: 'fixture_owner' }, timeout: 1 }, new AbortController().signal);
  await ready();
  const work = browser.contents;
  browser.setHandsOn(true);
  assert.equal(browser.contents, work, 'not while the engine uses it');
  await browser.handle({ v: 1, type: 'request', id: 2, generation: 1, op: 'close', args: {}, timeout: 1 }, new AbortController().signal);
  // The end of the work stops what loads, so a page that opened before it would be given up at once.
  browser.setHandsOn(true, true);
  browser.setHandsOn(true);
  assert.equal(browser.contents, work, 'not before the work has ended');
  await browser.endInvocation();
  const opened = [];
  WebContents.prototype.loadURL = async (url) => void opened.push(url);
  try {
    browser.setHandsOn(true);
    assert.deepEqual(opened, ['https://www.instagram.com/fixture_owner/']);
    browser.setHandsOn(true);
    assert.equal(opened.length, 1);
  } finally {
    delete WebContents.prototype.loadURL;
  }
  assert.equal(work.isDestroyed(), true);
  assert.equal(window.contentView.children[0].webContents, browser.contents);
  browser.dispose();
});

test('the owner sees pictures of the work while its place and the window are in sight', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const pictures = [];
  const { window, browser } = fixture({}, (jpeg) => pictures.push(jpeg));
  browser.setViewport({ x: 20, y: 30, width: 620, height: 700, visible: true });
  browser.beginInvocation();
  assert.deepEqual(pictures.splice(0), [null]);
  const paint = () => {
    for (let each = 0; each < 10; each++) browser.contents.emit('paint', {}, {}, { toJPEG: () => `picture ${each}` });
    t.mock.timers.tick(125);
    return pictures.splice(0);
  };
  assert.deepEqual(paint(), ['picture 9']);
  window.minimized = true;
  assert.deepEqual(paint(), []);
  window.minimized = false;
  browser.setViewport({ x: 20, y: 30, width: 620, height: 700, visible: false });
  assert.deepEqual(paint(), []);
  browser.dispose();
});

test('minimized invalid and hidden reports preserve the last validated visible geometry', () => {
  const { window, browser, view, preserved } = fixture();
  const valid = { x: 260, y: 180, width: 1000, height: 700, visible: true };
  browser.setViewport(valid);
  const bounds = { ...view.bounds };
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
  assert.equal(view.visible, false);
  preserved();

  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, bounds);
  assert.equal(view.visible, false);
  preserved();
});

test('resize cuts the view at the window and recovers from stale viewport reports', () => {
  const { window, browser, view, preserved } = fixture();
  const wide = { x: 274, y: 198, width: 980, height: 650, visible: true };
  browser.setViewport(wide);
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
});

test('resize retains the first minimized desired viewport through shrink restore and growth', () => {
  const { window, browser, view, preserved } = fixture();
  const desired = { x: 274, y: 198, width: 980, height: 650, visible: true };
  window.minimized = true;
  assert.equal(browser.setViewport(desired), true);
  window.bounds = { x: 0, y: 0, width: 660, height: 652 };
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(browser.setViewport(desired), false);
  assert.throws(
    () => browser.setViewport({ ...desired, width: Number.NaN }),
    (error) => error.code === 'protocol',
  );

  window.minimized = false;
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 386, height: 454 });
  window.bounds = { x: 0, y: 0, width: 1320, height: 960 };
  browser.layout();
  assert.deepEqual(view.bounds, { x: 274, y: 198, width: 980, height: 650 });
  assert.equal(view.visible, true);
  preserved();
});

test('no page is ever zoomed, because it would get smaller photos', () => {
  const { browser, view } = fixture();
  // As an earlier version left it, which got smaller photos.
  view.webContents.zoom = 0.5;
  browser.setViewport({ x: 10, y: 10, width: 900, height: 420, visible: true });
  for (const hands of [false, true, false]) {
    browser.setHandsOn(hands);
    assert.equal(view.webContents.zoom, 1);
  }
});

test('the owner sees the page of the work without its menu and its scroll bar', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const seen = [];
  const { browser } = fixture({}, (jpeg) => jpeg && seen.push(jpeg));
  browser.setViewport({ x: 10, y: 10, width: 469, height: 420, visible: true });
  browser.beginInvocation();
  await browser.handle({ v: 1, type: 'request', id: 1, generation: 1, op: 'begin', args: { profile: 'fixture_owner' }, timeout: 1 }, new AbortController().signal);
  await ready();
  const image = (width) => ({ getSize: () => ({ width, height: 840 }), crop: (part) => ({ toJPEG: () => part, resize: ({ width }) => ({ toJPEG: () => ({ ...part, drawn: width }) }) }), toJPEG: () => 'whole' });
  const paint = (width) => {
    browser.contents.emit('paint', {}, {}, image(width));
    t.mock.timers.tick(1000);
    return seen.pop();
  };
  browser.setHandsOn(false);
  // As wide as the photos need, with room for the menu and the bar, on a screen twice as sharp.
  const { window: own } = browser.contents;
  assert.deepEqual([own.sizes.at(-1), browser.contents.zoom], [[1025, 840], 1]);
  assert.deepEqual([browser.contents.told.at(-1).width, browser.contents.told.at(-1).height], [1025, 840]);
  assert.deepEqual(paint(2050), { x: 144, y: 0, width: 1876, height: 840, drawn: 938 });
  // A page this narrow has its menu at the bottom, and nothing at the left to hide.
  browser.setViewport({ x: 10, y: 10, width: 260, height: 420, visible: true });
  assert.deepEqual(own.sizes.at(-1), [665, 1050]);
  assert.deepEqual(paint(1330), { x: 0, y: 0, width: 1300, height: 840, drawn: 520 });
  browser.setHandsOn(true);
  assert.deepEqual([own.sizes.at(-1), browser.contents.zoom, paint(520)], [[260, 420], 1, 'whole']);
  assert.equal(browser.contents.told.at(-1).width, 260);
  browser.dispose();
});

test('what the owner scrolls away or covers in the app takes nothing from the page of the work', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const seen = [];
  const { window, browser } = fixture({}, (jpeg) => jpeg && seen.push(jpeg));
  // A small window: the place of the page is lower than a post with its buttons.
  const place = { x: 10, y: 300, width: 469, height: 200, visible: true, whole: 200 };
  browser.setViewport(place);
  browser.beginInvocation();
  await browser.handle({ v: 1, type: 'request', id: 1, generation: 1, op: 'begin', args: { profile: 'fixture_owner' }, timeout: 1 }, new AbortController().signal);
  await ready();
  browser.setHandsOn(false);
  const { sizes } = browser.contents.window;
  assert.deepEqual(sizes.at(-1), [1025, 720]);
  const changes = sizes.length;
  // Scrolled up, under the card of the new version, and cut by the window.
  for (const part of [{ y: 60, height: 120 }, { y: 180, height: 1 }, { y: 600, height: 40 }]) {
    browser.setViewport({ ...place, ...part });
    assert.equal(sizes.length, changes);
  }
  window.bounds = { ...window.bounds, height: 620 };
  browser.layout();
  assert.equal(sizes.length, changes);
  // The picture is the upper part of the page, as much as the whole place shows.
  const image = { getSize: () => ({ width: 2050, height: 1440 }), crop: (part) => ({ resize: ({ width }) => ({ toJPEG: () => ({ ...part, drawn: width }) }) }) };
  browser.contents.emit('paint', {}, {}, image);
  t.mock.timers.tick(1000);
  assert.deepEqual(seen.pop(), { x: 144, y: 0, width: 1876, height: 800, drawn: 938 });
  // A larger place does change it.
  browser.setViewport({ ...place, y: 60, height: 500, whole: 500 });
  assert.deepEqual(sizes.at(-1), [1025, 1000]);
  assert.throws(() => browser.setViewport({ ...place, whole: 0 }), (error) => error.code === 'protocol');
  browser.dispose();
});

test('nothing is cut at the right where the scroll bar lies over the page', async () => {
  bar.takes = 0;
  const { browser } = fixture();
  browser.setViewport({ x: 10, y: 10, width: 469, height: 420, visible: true });
  browser.beginInvocation();
  await browser.handle({ v: 1, type: 'request', id: 1, generation: 1, op: 'begin', args: { profile: 'fixture_owner' }, timeout: 1 }, new AbortController().signal);
  browser.setHandsOn(false);
  await ready();
  assert.deepEqual(browser.contents.window.sizes.at(-1), [1010, 840]);
  browser.dispose();
  bar.takes = 15;
});

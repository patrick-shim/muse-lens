// The real browser of the app over an invented page of Electron, for the tests beside.
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { after, before } from 'node:test';
import { chmod, lstat, mkdtemp, realpath, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { build } from 'esbuild';
import { pagesOf, ready } from './pages.mjs';

export const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-browser-failures-test-${randomUUID()}`;
export const profile = 'https://www.instagram.com/fixture_owner/';

let harness, BrowserHost, NavigationRateLimitObserver;

export function deferred() {
  let resolve, reject;
  const promise = new Promise((accept, refuse) => {
    resolve = accept;
    reject = refuse;
  });
  return { promise, resolve, reject };
}

export class DocumentDebugger extends EventEmitter {
  attached = false;
  commands = [];
  enable = deferred();
  isAttached() { return this.attached; }
  attach() { this.attached = true; }
  detach() {
    this.attached = false;
    this.emit('detach');
  }
  sendCommand(method) {
    assert(['Page.enable', 'Network.enable'].includes(method), 'snapshot cannot send a command');
    this.commands.push(method);
    return this.enable.promise;
  }
  async ready() {
    this.enable.resolve({});
    await new Promise(resolve => setImmediate(resolve));
  }
  event(method, value, sessionId) {
    this.emit('message', {}, method, value, sessionId);
  }
}

class WebContents extends EventEmitter {
  destroyed = false;
  loading = false;
  crashes = 0;
  address = profile;
  frameDestroyed = false;
  frameDetached = false;
  navigationHistory = { canGoBack: () => false };
  evaluate = () => Promise.resolve('ready');
  load = () => Promise.resolve();
  replace = () => Promise.resolve('reload_started');
  mainFrame = {
    processId: 11,
    routingId: 21,
    executeJavaScript: (script, gesture) => {
      const replacement = /\nlocation\.replace\(("(?:[^"\\]|\\.)*")\);'reload_started'$/.exec(
        script,
      );
      return replacement
        ? this.replace(JSON.parse(replacement[1]), script, gesture)
        : this.evaluate(script, gesture);
    },
    isDestroyed: () => this.frameDestroyed,
    get detached() {
      return this.owner.frameDetached;
    },
    get url() {
      return this.owner.address;
    },
    owner: this,
  };
  setWindowOpenHandler() {}
  setBackgroundThrottling() {}
  getZoomFactor() {
    return 1;
  }
  setZoomFactor() {}
  isDestroyed() {
    return this.destroyed;
  }
  isCrashed() {
    return this.crashed === true;
  }
  process = 4711;
  getOSProcessId() {
    return this.process;
  }
  isLoadingMainFrame() {
    return this.loading;
  }
  getURL() {
    return this.address;
  }
  getUserAgent() {
    return 'MuseLens proof fixture';
  }
  loadURL(url) {
    return this.load(url);
  }
  commit(url) {
    this.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
    this.address = url;
    this.emit('did-navigate', {}, url);
  }
  executeJavaScript(script, gesture) {
    return this.evaluate(script, gesture);
  }
  stop() {}
  /** As Electron, it is gone a moment later. */
  close() {
    this.closing = true;
    setImmediate(() => {
      this.destroyed = true;
      this.emit('destroyed');
    });
  }
  forcefullyCrashRenderer() {
    this.crashes++;
    this.frameDestroyed = true;
    this.frameDetached = true;
    this.loading = false;
    this.emit('render-process-gone');
  }
}

class WebContentsView {
  webContents = new WebContents();
  setBounds() {}
  getBounds() {
    return { x: 0, y: 0, width: 980, height: 720 };
  }
  setBorderRadius() {}
  setVisible() {}
}

before(async () => {
  const parent = await realpath(process.env['MUSELENS_BROWSER_FAILURES_TEST_ROOT'] ?? homedir());
  harness = await realpath(await mkdtemp(join(parent, 'muselens-browser-failures-test-')));
  await chmod(harness, 0o700);
  globalThis[Symbol.for(stubKey)] = { WebContentsView, ...pagesOf(WebContents) };
  const outfile = join(harness, 'browser-failures.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents: "export { BrowserHost } from './src/host/browser/browser.ts'; export { NavigationRateLimitObserver } from './src/host/instagram/rate-limit-response.ts';",
      resolveDir: sourceRoot,
      sourcefile: 'browser-failures-test-entry.ts',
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
        name: 'scoped-browser-failures-electron-stub',
        setup(plugin) {
          plugin.onResolve({ filter: /^electron$/ }, () => ({
            path: 'electron',
            namespace: 'browser-failures-test',
          }));
          plugin.onLoad({ filter: /.*/, namespace: 'browser-failures-test' }, () => ({
            loader: 'js',
            contents: `export const { BrowserWindow, WebContentsView, screen } = globalThis[Symbol.for(${JSON.stringify(stubKey)})];`,
          }));
        },
      },
    ],
  });
  assert.equal(compiled.warnings.length, 0);
  ({ BrowserHost, NavigationRateLimitObserver } = await import(pathToFileURL(outfile).href));
});

after(async () => {
  delete globalThis[Symbol.for(stubKey)];
  if (harness) {
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(lstat(harness), { code: 'ENOENT' });
  }
});

export async function fixture(minimized = false) {
  const window = {
    contentView: { addChildView() {}, removeChildView() {} },
    isDestroyed: () => false,
    isMinimized: () => minimized,
    getContentBounds: () => ({ x: 0, y: 0, width: 1320, height: 960 }),
    getNormalBounds: () => ({ x: 0, y: 0, width: 1336, height: 999 }),
    getBounds: () => ({ x: 0, y: 0, width: 1336, height: 999 }),
  };
  const session = new EventEmitter();
  for (const method of [
    'setPermissionRequestHandler',
    'setPermissionCheckHandler',
    'setDevicePermissionHandler',
    'setDisplayMediaRequestHandler',
  ])
    session[method] = () => {};
  session.cookies = { get: async () => [] };
  const patches = [];
  const browser = new BrowserHost(window, session, (patch) => patches.push(patch));
  const controller = new AbortController();
  let id = 0;
  const request = (op, args = {}, generation = 1, timeout = 0.1) => ({
    v: 1,
    type: 'request',
    id: ++id,
    generation,
    op,
    args,
    timeout,
  });
  const invoke = (r, observe) => browser.handle(r, controller.signal, observe);
  browser.beginInvocation();
  assert.equal(await invoke(request('begin', { profile: 'fixture_owner' })), 'ready');
  await ready();
  return { browser, contents: browser.contents, controller, request, invoke, patches, session };
}

export function privateFailure(errno) {
  const error = {};
  let reads = 0;
  for (const key of ['name', 'message', 'stack', 'code', 'url'])
    Object.defineProperty(error, key, {
      get() {
        reads++;
        throw new Error('private');
      },
    });
  if (errno !== undefined) Object.defineProperty(error, 'errno', { value: errno });
  return { error, reads: () => reads };
}

export { NavigationRateLimitObserver };

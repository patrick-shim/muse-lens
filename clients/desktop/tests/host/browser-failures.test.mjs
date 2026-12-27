import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { after, before, test } from 'node:test';
import { chmod, lstat, mkdtemp, readFile, realpath, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { runInNewContext } from 'node:vm';
import { build } from 'esbuild';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-browser-failures-test-${randomUUID()}`;
const profile = 'https://www.instagram.com/fixture_owner/';
let harness, BrowserHost, NavigationRateLimitObserver;

test('managed media failure diagnostics are opt-in closed projections of the existing observation', async () => {
  const probe = await readFile(join(sourceRoot, '../mac/Browser/BrowserProbe.js'), 'utf8');
  const legacy = { kind: 'loading', reason: 'native_media_unavailable' };
  function observe(mode, optIn, options = {}) {
    const queries = [],
      reads = { scroll: 0, viewport: 0, geometry: 0 };
    class Element {
      constructor(name) {
        this.name = name;
        this.isConnected = true;
        this.parentElement = null;
      }
      hasAttribute() {
        return false;
      }
      getAttribute() {
        return null;
      }
      closest() {
        return null;
      }
      getBoundingClientRect() {
        reads.geometry++;
        return { left: 0, top: 0, right: 500, bottom: 200, width: 500, height: 200 };
      }
      querySelectorAll(selector) {
        queries.push(`${this.name}:${selector}`);
        if (this.name === 'main' && selector === 'article')
          return mode === 'active_scope' ? [article, otherArticle] : [article];
        if (this.name === 'article' && selector === 'header a[href]') return [owner];
        if (['a[href]', 'img, video'].includes(selector)) return [];
        assert.fail(`Unexpected inert element query: ${this.name}:${selector}`);
      }
    }
    const main = new Element('main'),
      article = new Element('article'),
      otherArticle = new Element('other-article'),
      owner = new Element('owner'),
      surface = new Element('surface');
    article.parentElement = main;
    otherArticle.parentElement = main;
    owner.href = profile;
    surface.innerText = 'PRIVATE_BODY https://signed.example/?secret Log in to continue';
    const document = {
      body: null,
      querySelector(selector) {
        queries.push(`document:${selector}`);
        if (selector === 'article') return article;
        if (selector === 'main') return main;
        assert.fail(`Unexpected inert document query: ${selector}`);
      },
      querySelectorAll(selector) {
        queries.push(`document:${selector}`);
        if (selector === "input[type='password']" || selector === "[role='dialog']") return [];
        if (selector === "[role='dialog'], [role='alert'], h1, h2, [role='heading']")
          return mode === 'blocking_surface' ? [surface] : [];
        assert.fail(`Unexpected inert document query: ${selector}`);
      },
    };
    const window = {};
    Object.defineProperties(window, {
      scrollY: {
        get() {
          reads.scroll++;
          if (options.throwing) throw new Error('PRIVATE_GETTER');
          return Object.hasOwn(options, 'scroll') ? options.scroll : 414.4;
        },
      },
      innerHeight: {
        get() {
          reads.viewport++;
          return Object.hasOwn(options, 'viewport') ? options.viewport : 227.2;
        },
      },
    });
    let source = probe;
    if (options.unknownReason) {
      // Change only an inert refusal producer in memory, exercising the actual
      // transport projection's fallback for a future/untrusted reason value.
      const original = 'return { reason: "Cannot identify exactly one intended post article." };';
      assert(source.includes(original));
      source = source.replace(
        original,
        'return { reason: "PRIVATE_REASON https://signed.example/?secret" };',
      );
    }
    const payload = runInNewContext(
      `${source}\nwindow.InstagramProbe.transportMedia('PrivateCode','fixture_owner',false,null,${JSON.stringify(optIn)});`,
      {
        window,
        document,
        Element,
        URL,
        location: { href: 'https://www.instagram.com/p/PrivateCode/' },
        innerHeight: 227,
        innerWidth: 1000,
        getComputedStyle: () => ({ display: 'block', visibility: 'visible', opacity: '1' }),
      },
    );
    assert.doesNotMatch(payload, /PRIVATE|signed\.example|fixture_owner|PrivateCode|<|>/);
    return { reply: JSON.parse(payload), queries, reads };
  }
  for (const [stage, reason] of [
    ['blocking_surface', 'login_required'],
    ['active_scope', 'article_not_unique'],
    ['media_cardinality', 'unclassified'],
  ]) {
    const omitted = observe(stage, undefined),
      disabled = observe(stage, false),
      truthy = observe(stage, 'true'),
      enabled = observe(stage, true);
    assert.deepEqual(omitted.reply, legacy);
    assert.deepEqual(disabled.reply, legacy);
    assert.deepEqual(truthy.reply, legacy);
    assert.deepEqual(enabled.reply, {
      ...legacy,
      diagnostic: {
        stage,
        reason,
        ...(stage === 'media_cardinality' ? { mediaCount: 0 } : {}),
        scrollY: 414,
        viewportHeight: 227,
      },
    });
    assert.deepEqual(enabled.queries, omitted.queries, 'diagnostics add no DOM query');
    assert.equal(enabled.reads.geometry, omitted.reads.geometry);
    for (const baseline of [omitted, disabled, truthy]) {
      assert.equal(baseline.reads.scroll, 0);
      assert.equal(baseline.reads.viewport, 0);
    }
    assert.equal(enabled.reads.scroll, 1);
    assert.equal(enabled.reads.viewport, 1);
  }
  assert.equal(
    observe('active_scope', true, { unknownReason: true }).reply.diagnostic.reason,
    'unclassified',
  );
  assert.deepEqual(observe('active_scope', true, { throwing: true }).reply, legacy);
  assert.deepEqual(
    observe('active_scope', true, { scroll: Infinity, viewport: 'PRIVATE_NUMBER' }).reply,
    { ...legacy, diagnostic: { stage: 'active_scope', reason: 'article_not_unique' } },
  );
  assert.deepEqual(
    observe('active_scope', true, { scroll: -2e9, viewport: 2e9 }).reply.diagnostic,
    { stage: 'active_scope', reason: 'article_not_unique', scrollY: -1e9, viewportHeight: 1e9 },
  );
});

function deferred() {
  let resolve, reject;
  const promise = new Promise((accept, refuse) => {
    resolve = accept;
    reject = refuse;
  });
  return { promise, resolve, reject };
}

class DocumentDebugger extends EventEmitter {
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
  setVisible() {}
}

before(async () => {
  const parent = await realpath(process.env['MUSELENS_BROWSER_FAILURES_TEST_ROOT'] ?? homedir());
  harness = await realpath(await mkdtemp(join(parent, 'muselens-browser-failures-test-')));
  await chmod(harness, 0o700);
  globalThis[Symbol.for(stubKey)] = { WebContentsView, screen: {} };
  const outfile = join(harness, 'browser-failures.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents: "export { BrowserHost } from './src/host/browser.ts'; export { NavigationRateLimitObserver } from './src/host/rate-limit-response.ts';",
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
            contents: `export const { WebContentsView, screen } = globalThis[Symbol.for(${JSON.stringify(stubKey)})];`,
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

async function fixture(minimized = false) {
  const window = {
    contentView: { addChildView() {}, removeChildView() {} },
    isDestroyed: () => false,
    isMinimized: () => minimized,
    getContentBounds: () => ({ x: 0, y: 0, width: 1320, height: 960 }),
  };
  const session = new EventEmitter();
  for (const method of [
    'setPermissionRequestHandler',
    'setPermissionCheckHandler',
    'setDevicePermissionHandler',
    'setDisplayMediaRequestHandler',
  ])
    session[method] = () => {};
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
  return { browser, contents: browser.contents, controller, request, invoke, patches, session };
}

function privateFailure(errno) {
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

test('Instagram account switch replaces the owned view and clears Instagram cookies before login', async () => {
  const { browser, contents, patches, session } = await fixture(true);
  const cleared = deferred();
  const calls = [];
  session.clearData = (options) => {
    assert.equal(contents.closing, true);
    assert.notEqual(browser.contents, contents);
    assert.deepEqual(options, {
      origins: ['https://www.instagram.com'],
      dataTypes: ['cookies'],
      originMatchingMode: 'origin-in-all-contexts',
    });
    calls.push('clear');
    return cleared.promise;
  };
  session.cookies = {
    flushStore: async () => {
      calls.push('flush');
    },
  };

  await assert.rejects(browser.switchInstagramAccount(), { code: 'busy' });
  assert.equal(contents.isDestroyed(), false);
  await browser.endInvocation();
  const switching = browser.switchInstagramAccount();
  browser.contents.load = async (url) => {
    calls.push(url);
  };
  try {
    assert.throws(() => browser.beginInvocation(), { code: 'busy' });
    await assert.rejects(browser.switchInstagramAccount(), { code: 'busy' });
    assert.deepEqual(calls, ['clear']);
  } finally {
    cleared.resolve();
  }
  await switching;
  assert.deepEqual(calls, ['clear', 'flush', 'https://www.instagram.com/accounts/login/']);
  assert.equal(patches.at(-1).loading, false);
  browser.beginInvocation();
  await browser.endInvocation();
});

test('Instagram account switch stops before login when clearing or flushing fails', async () => {
  for (const stage of ['clear', 'flush']) {
    const { browser, session, patches } = await fixture(true);
    await browser.endInvocation();
    const privateError = privateFailure();
    let navigations = 0;
    let flushes = 0;
    session.clearData = async () => {
      browser.contents.load = async () => {
        navigations++;
      };
      if (stage === 'clear') throw privateError.error;
    };
    session.cookies = {
      flushStore: async () => {
        flushes++;
        throw privateError.error;
      },
    };
    await assert.rejects(browser.switchInstagramAccount(), { code: 'account_switch_failed' });
    assert.equal(navigations, 0);
    assert.equal(privateError.reads(), 0);
    assert.equal(flushes, stage === 'flush' ? 1 : 0);
    assert.equal(patches.at(-1).loading, false);
    browser.beginInvocation();
    await browser.endInvocation();
  }
});

test('owned navigation observation preserves unknown stages and exact request correlation without commands', async () => {
  const transport = new DocumentDebugger();
  let destroyed = false;
  const observer = new NavigationRateLimitObserver({
    debugger: transport,
    isDestroyed: () => destroyed,
  });
  const empty = {
    enableReady: false, enableReadyAtWatch: false, ambiguous: false,
    requestObserved: null, responseObserved: null, extraInfoObserved: null,
    frameCommitObserved: null, loadingFailedObserved: null,
  };
  const sendRequest = () => transport.event('Network.requestWillBeSent', {
    type: 'Document', requestId: 'PRIVATE_REQUEST', frameId: 'PRIVATE_FRAME',
    loaderId: 'PRIVATE_LOADER', request: {url: profile, method: 'GET'},
  });
  try {
    assert.equal(observer.pending(profile), null);
    observer.watch(profile);
    assert.deepEqual(observer.pending(profile), empty);
    await transport.ready();
    assert.deepEqual(observer.pending(profile), {...empty, enableReady: true},
      'late enable cannot establish that unobserved events did not occur');
    sendRequest();
    assert.deepEqual(observer.pending(profile), {...empty, enableReady: true, requestObserved: true});

    observer.watch(profile);
    const ready = {...empty, enableReady: true, enableReadyAtWatch: true,
      requestObserved: false, responseObserved: false, extraInfoObserved: false,
      frameCommitObserved: false, loadingFailedObserved: false};
    assert.deepEqual(observer.pending(profile), ready);
    transport.event('Network.requestWillBeSent', {
      type: 'Document', requestId: 'FOREIGN_REQUEST', frameId: 'FOREIGN_FRAME',
      loaderId: 'FOREIGN_LOADER', request: {url: 'https://foreign.invalid/PRIVATE', method: 'GET'},
    });
    assert.deepEqual(observer.pending(profile), ready);
    sendRequest();
    assert.deepEqual(observer.pending(profile), {...ready, requestObserved: true});
    transport.event('Network.responseReceivedExtraInfo', {
      requestId: 'FOREIGN_REQUEST', statusCode: 429, headers: {PRIVATE_HEADER: 'PRIVATE_VALUE'},
    });
    assert.equal(observer.pending(profile).extraInfoObserved, false);
    transport.event('Network.responseReceivedExtraInfo', {
      requestId: 'PRIVATE_REQUEST', statusCode: 429, headers: {PRIVATE_HEADER: 'PRIVATE_VALUE'},
    });
    assert.deepEqual(observer.pending(profile), {...ready, requestObserved: true, extraInfoObserved: true});
    transport.event('Network.responseReceived', {
      requestId: 'PRIVATE_REQUEST', type: 'Document', loaderId: 'PRIVATE_LOADER',
      frameId: 'PRIVATE_FRAME', hasExtraInfo: true,
      response: {url: profile, status: 429, securityState: 'secure', securityDetails: {protocol: 'TLS'}},
    });
    const response = {...ready, requestObserved: true, responseObserved: true, extraInfoObserved: true};
    assert.deepEqual(observer.pending(profile), response);
    assert.deepEqual(observer.response(profile), {source: 'unknown'}, 'pending facts grant no rate provenance');
    transport.event('Page.frameNavigated', {
      frame: {id: 'PRIVATE_FRAME', loaderId: 'PRIVATE_LOADER', url: profile},
    });
    assert.deepEqual(observer.pending(profile), {...response, frameCommitObserved: true});
    assert.deepEqual(observer.response(profile), {source: 'network'});
    assert.equal(observer.pending('https://www.instagram.com/other/'), null);
    destroyed = true;
    assert.equal(observer.pending(profile), null);
    destroyed = false;

    observer.watch(profile);
    sendRequest();
    transport.event('Network.requestWillBeSent', {requestId: 'PRIVATE_REQUEST', redirectResponse: {}});
    const ambiguous = {...empty, enableReady: true, enableReadyAtWatch: true, ambiguous: true};
    assert.deepEqual(observer.pending(profile), ambiguous);
    observer.watch(profile);
    sendRequest();
    transport.event('Network.loadingFailed', {requestId: 'FOREIGN_REQUEST', errorText: 'PRIVATE_ERROR'});
    assert.equal(observer.pending(profile).loadingFailedObserved, false);
    transport.event('Network.loadingFailed', {requestId: 'PRIVATE_REQUEST', errorText: 'PRIVATE_ERROR'});
    assert.deepEqual(observer.pending(profile), {...ambiguous, loadingFailedObserved: true});
    assert.deepEqual(observer.response(profile), {source: 'unknown'});
    assert.doesNotMatch(JSON.stringify(observer.pending(profile)), /PRIVATE|FOREIGN|instagram|https:/);
    assert.deepEqual(transport.commands, ['Page.enable', 'Network.enable']);
    assert.equal(transport.listenerCount('message'), 1);
  } finally {
    observer.close();
  }
  assert.equal(observer.pending(profile), null);
  assert.equal(transport.listenerCount('message'), 0);
  assert.equal(transport.listenerCount('detach'), 0);
  const foreign = new DocumentDebugger();
  foreign.attached = true;
  const unowned = new NavigationRateLimitObserver({debugger: foreign, isDestroyed: () => false});
  unowned.watch(profile);
  assert.equal(unowned.pending(profile), null);
  assert.deepEqual(foreign.commands, []);
  unowned.close();
  assert.equal(foreign.isAttached(), true, 'an unowned debugger remains untouched');
});

test('navigation interruption snapshots passive network stages before quarantine without replay', async () => {
  for (const mode of ['profile', 'post', 'other', 'late-enable', 'observer-throws']) {
    const f = await fixture(true);
    await f.browser.endInvocation();
    const transport = new DocumentDebugger();
    f.contents.debugger = transport;
    f.browser.beginInvocation();
    assert.equal(await f.invoke(f.request('begin', {profile: 'fixture_owner'})), 'ready');
    if (mode !== 'late-enable') await transport.ready();
    const url = mode === 'post' ? 'https://www.instagram.com/p/PrivateCode/' :
      mode === 'other' ? 'https://www.instagram.com/' : profile;
    if (mode === 'observer-throws')
      f.browser.rateLimitObserver.pending = () => { throw Error('PRIVATE_OBSERVER_FAILURE'); };
    const pending = deferred(), facts = [];
    let loads = 0;
    f.contents.address = '';
    f.contents.loading = true;
    f.contents.evaluate = () => assert.fail('network diagnostics cannot evaluate a page');
    f.contents.load = () => {
      loads++;
      f.contents.emit('did-start-navigation', {isMainFrame: true, isSameDocument: false, url});
      if (mode === 'late-enable') void transport.ready();
      if (mode === 'profile' || mode === 'post') {
        transport.event('Network.requestWillBeSent', {
          type: 'Document', requestId: 'PRIVATE_REQUEST', frameId: 'PRIVATE_FRAME',
          loaderId: 'PRIVATE_LOADER', request: {url, method: 'GET'},
        });
        if (mode === 'profile') transport.event('Network.responseReceivedExtraInfo', {
          requestId: 'PRIVATE_REQUEST', statusCode: 200, headers: {PRIVATE_HEADER: 'PRIVATE_VALUE'},
        });
        else transport.event('Network.responseReceived', {
          requestId: 'PRIVATE_REQUEST', type: 'Document', loaderId: 'PRIVATE_LOADER',
          frameId: 'PRIVATE_FRAME', response: {url, status: 200},
        });
      }
      return pending.promise;
    };
    try {
      await assert.rejects(f.invoke(f.request('navigate', {url}, 1, 0.02), fact => {
        if (fact.reason !== 'navigation_incomplete') return;
        assert.equal(f.contents.crashes, 0);
        assert.equal(f.contents.frameDestroyed, false);
        facts.push(fact);
      }), {code: 'timeout'});
      assert.equal(facts.length, 1);
      const fact = facts[0], network = fact.network;
      assert.equal(fact.requestedRouteKind, ['post', 'other'].includes(mode) ? mode : 'profile');
      assert.equal(fact.navigationStarted, true);
      assert.equal(fact.commitObserved, false);
      assert.equal(fact.commitAdmitted, false);
      assert.equal(fact.documentChanged, false);
      assert.equal(fact.httpStatus, null, 'passive response does not manufacture a native commit');
      if (mode === 'observer-throws') assert.equal(network, null);
      else {
        assert.equal(network.enableReady, true);
        assert.equal(network.enableReadyAtWatch, mode !== 'late-enable');
        assert.equal(network.ambiguous, false);
        if (mode === 'late-enable') {
          for (const key of ['requestObserved','responseObserved','extraInfoObserved','frameCommitObserved','loadingFailedObserved'])
            assert.equal(network[key], null);
        } else {
          assert.equal(network.requestObserved, ['profile', 'post'].includes(mode));
          assert.equal(network.responseObserved, mode === 'post');
          assert.equal(network.extraInfoObserved, mode === 'profile');
          assert.equal(network.frameCommitObserved, false);
          assert.equal(network.loadingFailedObserved, false);
        }
      }
      assert.doesNotMatch(JSON.stringify(fact), /PRIVATE|PrivateCode|fixture_owner|https:/);
      assert.equal(loads, 1);
      assert.equal(f.contents.crashes, 1);
      assert.deepEqual(transport.commands, ['Page.enable', 'Network.enable']);
      await f.invoke(f.request('close'));
    } finally {
      await f.browser.endInvocation();
      pending.reject(privateFailure(-3).error);
      await Promise.resolve();
    }
    assert.equal(facts.length, 1, 'teardown cannot duplicate the closed snapshot');
    assert.equal(transport.listenerCount('message'), 0);
  }
});

test('navigation interruption captures native facts before the fuse without granting an acknowledgment', async () => {
  for (const boundary of ['timeout', 'cancel']) {
    for (const state of ['pending', 'started', 'settled', 'conflicting-commit']) {
      const f = await fixture(true);
      const pending = deferred();
      f.contents.address = '';
      f.contents.loading = true;
      let loads = 0;
      f.contents.evaluate = () =>
        assert.fail('incomplete navigation diagnostics must not execute page JavaScript');
      f.contents.load = (url) => {
        loads++;
        if (state === 'started' || state === 'conflicting-commit') {
          f.contents.emit('did-start-navigation', {
            isMainFrame: true,
            isSameDocument: false,
            url,
          });
        }
        if (state === 'conflicting-commit') {
          f.contents.emit('did-start-navigation', {
            isMainFrame: true,
            isSameDocument: false,
            url: 'https://www.instagram.com/PRIVATE_CONFLICT/?secret',
          });
          f.contents.address = url;
          f.contents.emit('did-navigate', {}, url, 200);
        }
        return state === 'settled' ? Promise.resolve() : pending.promise;
      };
      const facts = [];
      const work = f.invoke(f.request('navigate', { url: profile }, 1, 0.02), (value) => {
        if (value.reason !== 'navigation_incomplete') return;
        assert.equal(f.contents.crashes, 0, 'snapshot must precede the uncertain-operation fuse');
        assert.equal(f.contents.frameDestroyed, false);
        facts.push(value);
        throw new Error('PRIVATE_OBSERVER_FAILURE');
      });
      if (boundary === 'cancel') f.controller.abort();
      await assert.rejects(
        work,
        (error) => error.code === (boundary === 'cancel' ? 'cancelled' : 'timeout'),
      );
      assert.equal(f.contents.crashes, 1);
      assert.equal(loads, 1, 'diagnostics never dispatch another navigation');
      assert.equal(facts.length, 1);
      const fact = facts[0];
      assert.equal(fact.reason, 'navigation_incomplete');
      assert.equal(fact.document, 0);
      assert.equal(fact.documentChanged, state === 'conflicting-commit');
      assert.equal(fact.navigationStarted, ['started', 'conflicting-commit'].includes(state));
      assert.equal(fact.conflictingStart, state === 'conflicting-commit');
      assert.equal(fact.commitObserved, state === 'conflicting-commit');
      assert.equal(fact.commitAdmitted, false);
      assert.equal(fact.loadSettled, state === 'settled');
      assert.equal(fact.urlEmpty, state !== 'conflicting-commit');
      assert.equal(fact.requestedRouteMatch, state === 'conflicting-commit');
      assert.equal(fact.frameLive, true);
      assert.equal(fact.frameDestroyed, false);
      assert.equal(fact.frameDetached, false);
      assert.equal(fact.frameUrlEmpty, state !== 'conflicting-commit');
      assert.equal(fact.frameRequestedRouteMatch, state === 'conflicting-commit');
      assert.equal(fact.loading, true);
      assert.equal(fact.httpStatus, state === 'conflicting-commit' ? 200 : null);
      assert.equal(fact.nativeError, null);
      assert.equal(fact.requestedRouteKind, 'profile');
      assert.equal(fact.network, null);
      assert.doesNotMatch(JSON.stringify(fact), /PRIVATE|secret|instagram|fixture_owner|https:/);
      assert.equal(
        f.contents.listenerCount('did-navigate'),
        1,
        'only the lifetime document listener remains',
      );
      assert.equal(f.contents.listenerCount('did-start-navigation'), 1);
      await f.invoke(f.request('close'));
      if (state !== 'settled') pending.reject(privateFailure(-3).error);
      await Promise.resolve();
      assert.equal(
        facts.length,
        1,
        'teardown and late rejection cannot duplicate the pre-fuse snapshot',
      );
    }
  }
});

test('navigation interruption keeps unavailable native facts unknown and successful commits silent', async () => {
  const f = await fixture(true);
  const pending = deferred();
  f.contents.load = () => pending.promise;
  f.contents.getURL = () => {
    throw new Error('PRIVATE_NATIVE_ADDRESS');
  };
  Object.defineProperty(f.contents, 'mainFrame', {
    get() {
      throw new Error('PRIVATE_NATIVE_FRAME');
    },
  });
  const facts = [];
  await assert.rejects(
    f.invoke(f.request('navigate', { url: profile }, 1, 0.02), (value) => facts.push(value)),
    { code: 'timeout' },
  );
  const fact = facts.find((value) => value.reason === 'navigation_incomplete');
  assert(fact);
  for (const key of [
    'urlEmpty',
    'requestedRouteMatch',
    'frameDestroyed',
    'frameDetached',
    'frameLive',
    'frameUrlEmpty',
    'frameRequestedRouteMatch',
  ])
    assert.equal(fact[key], null);
  assert.doesNotMatch(JSON.stringify(facts), /PRIVATE|https:|fixture_owner/);
  await f.invoke(f.request('close'));
  pending.resolve();

  const good = await fixture();
  const goodFacts = [];
  good.contents.load = (url) => {
    good.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
    good.contents.address = url;
    good.contents.emit('did-navigate', {}, url, 200);
    return Promise.resolve();
  };
  assert.equal(
    await good.invoke(good.request('navigate', { url: profile }), (value) => goodFacts.push(value)),
    'started',
  );
  assert.deepEqual(goodFacts, []);
  assert.equal(good.contents.crashes, 0);
  await good.invoke(good.request('close'));
});

test('pending owned navigation reports once before stop with immutable redacted attribution', async () => {
  for (const boundary of ['close', 'end']) {
    const f = await fixture();
    const pending = deferred();
    f.contents.load = (url) => { f.contents.commit(url); return pending.promise; };
    f.contents.loading = true;
    let stops = 0;
    f.contents.stop = () => {
      stops++;
      f.contents.loading = false;
      f.contents.address = 'private-stop-url';
    };
    const facts = [],
      closeFacts = [];
    const request = f.request('navigate', { url: profile });
    assert.equal(
      await f.invoke(request, (value) => {
        assert.equal(stops, 0, 'capture must precede native stop');
        facts.push(value);
        throw new Error('private-observer-error');
      }),
      'started',
    );
    request.id = 999;
    request.generation = 99;
    request.args.url = 'https://signed.example/?private-request';
    if (boundary === 'end') {
      f.contents.address = `${profile}?private-observed#state`;
      f.contents.emit('did-navigate', {}, profile);
      await f.browser.endInvocation();
    } else {
      f.contents.address = '';
      await assert.rejects(
        f.invoke(f.request('close', {}, 2)),
        (error) => error.code === 'stale_session',
      );
      assert.equal(stops, 0);
      assert.equal(await f.invoke(f.request('close'), (value) => closeFacts.push(value)), 'closed');
    }
    assert.equal(stops, 1);
    assert.deepEqual(closeFacts, []);
    assert.deepEqual(facts, [
      {
        reason: 'load_pending_at_stop',
        op: 'navigate',
        requestId: 2,
        generation: 1,
        invocation: 1,
        document: 0,
        documentChanged: true,
        contentsDestroyed: false,
        frameDestroyed: null,
        frameDetached: null,
        loading: true,
        nativeError: null,
        pending: true,
        urlEmpty: boundary === 'close',
        requestedRouteMatch: boundary === 'end',
      },
    ]);
    assert.equal(/private|signed\.example|instagram\.com/.test(JSON.stringify(facts)), false);
    const error = privateFailure(-3);
    pending.reject(error.error);
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(facts.length, 1, 'a post-stop rejection cannot append stale facts');
    assert.equal(error.reads(), 0);
    assert.equal(f.contents.crashes, 0);
  }

  for (const replacement of ['success', 'pending', 'reload']) {
    const f = await fixture();
    const old = deferred(),
      current = deferred();
    let calls = 0;
    f.contents.load = (url) => { f.contents.commit(url); return ++calls === 1 ? old.promise : current.promise; };
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      return current.promise.then(() => {
        f.contents.emit('did-finish-load');
        return 'reload_started';
      });
    };
    const facts = [];
    const observe = (value) => facts.push(value);
    const first = f.request('navigate', { url: profile });
    assert.equal(await f.invoke(first, observe), 'started');
    const next = f.request(replacement === 'reload' ? 'reload' : 'navigate', { url: profile });
    const work = f.invoke(next, observe);
    if (replacement === 'reload') {
      f.contents.emit('did-navigate', {}, profile);
      current.resolve();
      assert.equal(await work, 'reload_scheduled');
    } else {
      assert.equal(await work, 'started');
      if (replacement === 'success') current.resolve();
    }
    await Promise.resolve();
    assert.equal(await f.invoke(f.request('close')), 'closed');
    assert.equal(facts.length, replacement === 'pending' ? 1 : 0);
    if (replacement === 'pending') {
      assert.equal(facts[0].requestId, next.id);
      assert.equal(facts[0].reason, 'load_pending_at_stop');
      assert.equal(facts[0].urlEmpty, false);
      assert.equal(facts[0].requestedRouteMatch, true);
    }
    old.reject(privateFailure(-3).error);
    if (replacement === 'pending') current.reject(privateFailure(-3).error);
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(facts.length, replacement === 'pending' ? 1 : 0);
    assert.equal(f.contents.crashes, 0);
  }

  for (const lifetime of ['settled', 'abort', 'replace', 'new_invocation']) {
    const f = await fixture();
    const pending = deferred();
    f.contents.load = (url) => { f.contents.commit(url); return pending.promise; };
    const facts = [];
    assert.equal(
      await f.invoke(f.request('navigate', { url: profile }), (value) => facts.push(value)),
      'started',
    );
    let generation = 1;
    if (lifetime === 'settled') pending.resolve();
    else if (lifetime === 'abort') f.controller.abort();
    else if (lifetime === 'replace') {
      assert.equal(await f.invoke(f.request('replace', { previous_generation: 1 }, 2)), 'replaced');
      generation = 2;
    } else {
      f.browser.beginInvocation();
      assert.equal(await f.invoke(f.request('begin', { profile: 'fixture_owner' })), 'ready');
    }
    await Promise.resolve();
    assert.equal(await f.invoke(f.request('close', {}, generation)), 'closed');
    if (lifetime !== 'settled') pending.reject(privateFailure(-3).error);
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(
      facts,
      [],
      'successful or invalidated ownership cannot produce pending-load facts',
    );
  }
});

test('execution rejection captures immutable facts before teardown and keeps its fault', async () => {
  const f = await fixture();
  const pending = deferred();
  const privateError = privateFailure();
  Object.defineProperty(privateError.error, 'errno', {
    get() {
      throw new Error('private');
    },
  });
  f.contents.loading = true;
  f.contents.evaluate = (script, gesture) => {
    assert.match(script, /^\{\nconst muselensBrowserOperationDeadlineUnixMs = \d+;\nif\(Date\.now\(\)>muselensBrowserOperationDeadlineUnixMs\)throw new Error\('expired'\);\n/);
    assert.equal(gesture, false);
    return pending.promise;
  };
  const facts = [];
  const r = f.request('evaluate', { script: 'private source remains inside execution' });
  const work = f.invoke(r, (value) => {
    assert.equal(f.contents.crashes, 0);
    facts.push(value);
    throw new Error('observer failure');
  });
  r.id = 99;
  f.contents.emit('did-navigate', {}, profile);
  pending.reject(privateError.error);
  await assert.rejects(work, (error) => error.code === 'navigation_failed');
  assert.deepEqual(facts, [
    {
      reason: 'execution_rejected',
      op: 'evaluate',
      requestId: 2,
      generation: 1,
      invocation: 1,
      document: 0,
      documentChanged: true,
      contentsDestroyed: false,
      frameDestroyed: false,
      frameDetached: false,
      loading: true,
      nativeError: null,
    },
  ]);
  assert.equal(f.contents.crashes, 1);
  assert.equal(f.contents.frameDestroyed, true);
  assert.equal(f.browser.quarantined, false);
  assert.equal(privateError.reads(), 0);
});

test('disposed or inaccessible native frame facts never replace the original rejection', async () => {
  for (const unavailable of [false, true]) {
    const f = await fixture();
    f.contents.frameDestroyed = true;
    f.contents.frameDetached = true;
    if (unavailable) {
      f.contents.mainFrame.isDestroyed = () => {
        throw new Error('private');
      };
      Object.defineProperty(f.contents.mainFrame, 'detached', {
        get() {
          throw new Error('private');
        },
      });
      f.contents.isLoadingMainFrame = () => {
        throw new Error('private');
      };
    }
    f.contents.evaluate = () => Promise.reject('private rejection value');
    const facts = [];
    await assert.rejects(
      f.invoke(f.request('evaluate', { script: 'true' }), (value) => facts.push(value)),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(facts.length, 1);
    assert.equal(facts[0].frameDestroyed, unavailable ? null : true);
    assert.equal(facts[0].frameDetached, unavailable ? null : true);
    assert.equal(facts[0].loading, unavailable ? null : false);
    assert.equal(JSON.stringify(facts).includes('private'), false);
  }
});

test('successful normalization emits no failure facts', async () => {
  const f = await fixture();
  const facts = [];
  for (const [value, expected] of [
    [null, ''],
    [7, '7'],
    [{ ready: true }, '{"ready":true}'],
  ]) {
    f.contents.evaluate = () => Promise.resolve(value);
    assert.equal(
      await f.invoke(f.request('evaluate', { script: 'value' }), (v) => facts.push(v)),
      expected,
    );
  }
  assert.deepEqual(facts, []);
  assert.equal(f.contents.crashes, 0);
});

test('synchronous execution rejection retains its original value and teardown behavior', async () => {
  const f = await fixture();
  const privateError = privateFailure();
  f.contents.evaluate = () => {
    throw privateError.error;
  };
  const facts = [];
  await assert.rejects(
    f.invoke(f.request('evaluate', { script: 'true' }), (value) => facts.push(value)),
    (error) => error === privateError.error,
  );
  assert.equal(facts.length, 1);
  assert.equal(facts[0].reason, 'execution_rejected');
  assert.equal(f.contents.crashes, 0);
  assert.equal(privateError.reads(), 0);
});

test('managed load rejection reports only native integer errno and retains started acknowledgment', async () => {
  const f = await fixture();
  const pending = deferred();
  const privateError = privateFailure(-105);
  f.contents.load = (url) => {
    assert.equal(url, profile);
    f.contents.commit(url);
    return pending.promise;
  };
  const facts = [];
  assert.equal(
    await f.invoke(f.request('navigate', { url: profile }), (v) => facts.push(v)),
    'started',
  );
  pending.reject(privateError.error);
  await Promise.resolve();
  assert.deepEqual(facts, [
    {
      reason: 'load_rejected',
      op: 'navigate',
      requestId: 2,
      generation: 1,
      invocation: 1,
      document: 0,
      documentChanged: true,
      contentsDestroyed: false,
      frameDestroyed: null,
      frameDetached: null,
      loading: false,
      nativeError: -105,
    },
  ]);
  assert.equal(privateError.reads(), 0);
  assert.equal(f.contents.crashes, 0);
});

test('superseded managed loads suppress only old failure facts and preserve status callbacks', async () => {
  for (const op of ['navigate', 'reload']) {
    const f = await fixture();
    const oldLoad = deferred();
    const currentLoad = deferred();
    let loads = 0;
    f.contents.load = (url) => { f.contents.commit(url); return ++loads === 1 ? oldLoad.promise : currentLoad.promise; };
    f.contents.replace = () => currentLoad.promise;
    const facts = [];
    const observe = (value) => facts.push(value);
    assert.equal(await f.invoke(f.request('navigate', { url: profile }), observe), 'started');
    const current = f.request(op, { url: profile });
    const work = f.invoke(current, observe);
    if (op === 'navigate') {
      assert.equal(await work, 'started');
      // Ordinary readiness evaluations must not supersede native load ownership.
      assert.equal(await f.invoke(f.request('evaluate', { script: 'true' }), observe), 'ready');
    }
    const committedPatches = op === 'navigate' ? [{ address: profile }, { address: profile }]
      : [{ address: profile }];
    assert.deepEqual(f.patches, committedPatches, 'only acknowledged commits change the address');
    oldLoad.reject(privateFailure(-3).error);
    await Promise.resolve();
    assert.deepEqual(facts, []);
    const status = { loading: false, message: 'Page navigation did not finish; check Instagram' };
    assert.deepEqual(f.patches, [...committedPatches, status], 'the pre-existing old-load status callback is unchanged');
    currentLoad.reject(privateFailure(-105).error);
    if (op === 'reload') await assert.rejects(work, (error) => error.code === 'navigation_failed');
    else await Promise.resolve();
    assert.equal(facts.length, 1);
    assert.equal(facts[0].requestId, current.id);
    assert.equal(facts[0].op, op);
    assert.equal(facts[0].nativeError, -105);
    assert.deepEqual(
      f.patches.slice(committedPatches.length, committedPatches.length + (op === 'reload' ? 1 : 2)),
      op === 'reload' ? [status] : [status, status],
    );
    assert.equal(f.contents.crashes, op === 'reload' ? 1 : 0);
  }
});

test('load errno rejects accessors, inherited values and non-native numeric shapes', async () => {
  const accessor = Object.defineProperty({}, 'errno', {
    get() {
      throw new Error('private');
    },
  });
  const errors = [
    accessor,
    Object.create({ errno: -3 }),
    ...[NaN, Infinity, '-3', -3.5, 2 ** 31].map((errno) => ({ errno })),
  ];
  for (const error of errors) {
    const f = await fixture();
    f.contents.load = () => Promise.reject(error);
    const facts = [];
    await assert.rejects(f.invoke(f.request('navigate', { url: profile }), (v) => facts.push(v)),
      (fault) => fault.code === 'navigation_failed');
    assert.equal(facts.length, 1);
    assert.equal(facts[0].nativeError, null);
    assert.equal(facts[0].documentChanged, false, 'no existing document can acknowledge a failed load');
  }
});

test('reload rejection is attributed before teardown and preserves navigation_failed', async () => {
  const f = await fixture();
  const privateError = privateFailure(-3);
  f.contents.replace = () => Promise.reject(privateError.error);
  const facts = [];
  await assert.rejects(
    f.invoke(f.request('reload', { url: profile }), (value) => {
      assert.equal(f.contents.crashes, 0);
      facts.push(value);
    }),
    (error) => error.code === 'navigation_failed',
  );
  assert.equal(facts.length, 1);
  assert.equal(facts[0].op, 'reload');
  assert.equal(facts[0].nativeError, -3);
  assert.equal(f.contents.crashes, 1);
  assert.equal(privateError.reads(), 0);
});

test('late load failures stay silent after abort, close, replacement or a new invocation', async () => {
  for (const boundary of ['abort', 'close', 'replace', 'invocation']) {
    const f = await fixture();
    const pending = deferred();
    f.contents.load = (url) => { f.contents.commit(url); return pending.promise; };
    const facts = [];
    assert.equal(
      await f.invoke(f.request('navigate', { url: profile }), (v) => facts.push(v)),
      'started',
    );
    if (boundary === 'abort') f.controller.abort();
    else if (boundary === 'close') await f.invoke(f.request('close'));
    else if (boundary === 'replace')
      await f.invoke(f.request('replace', { previous_generation: 1 }, 2));
    else {
      await f.browser.endInvocation();
      f.browser.beginInvocation();
      await f.invoke(f.request('begin', { profile: 'fixture_owner' }));
    }
    const beforeLateFailure = [...facts];
    pending.reject(privateFailure(-3).error);
    await Promise.resolve();
    assert.deepEqual(facts, beforeLateFailure);
  }
});

test('evaluation cancellation and timeout remain unchanged and emit no execution rejection', async () => {
  for (const cancelled of [true, false]) {
    const f = await fixture();
    const pending = deferred();
    f.contents.evaluate = () => pending.promise;
    const facts = [];
    const work = f.invoke(f.request('evaluate', { script: 'pending' }), (v) => facts.push(v));
    if (cancelled) f.controller.abort();
    await assert.rejects(work, (error) => error.code === (cancelled ? 'cancelled' : 'timeout'));
    pending.reject('private late failure');
    await Promise.resolve();
    assert.deepEqual(facts, []);
    assert.equal(f.contents.crashes, 1);
  }
});

function committedReload(f, finalAddress) {
  const loads = [];
  f.contents.replace = (url, _script, gesture) => {
    assert.equal(gesture, false);
    loads.push(url);
    f.contents.address = finalAddress ?? url;
    f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
    f.contents.emit('did-navigate', {}, f.contents.address);
    f.contents.emit('did-finish-load');
    return Promise.resolve('reload_started');
  };
  return loads;
}

test('reload route guard: observed display state and canonical aliases retain exact identity', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    [post.slice(0, -1), post],
    [`${post}?img_index=2`, post],
    [`${post}?display=1#slide2`, post],
    ['https://instagram.com/p/RouteCode_1/', post],
    ['https://www.instagram.com/reel/RouteCode_1/', post],
    ['https://www.instagram.com/tv/RouteCode_1/', post],
    ['https://www.instagram.com:443/p/RouteCode_1/', post],
    ['https://www.instagram.com/FIXTURE_OWNER/?display=grid', profile],
    ['https://instagram.com/fixture_owner#grid', profile],
  ];
  for (const [observed, requested] of cases) {
    const f = await fixture();
    f.contents.address = observed;
    const loads = committedReload(f);
    const facts = [];
    assert.equal(
      await f.invoke(f.request('reload', { url: requested }), (value) => facts.push(value)),
      'reload_scheduled',
      observed,
    );
    assert.deepEqual(loads, [requested]);
    assert.deepEqual(facts, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: unsafe or different observed identities never dispatch a load', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    'https://www.instagram.com/x/../p/RouteCode_1/',
    'https://www.instagram.com/%2e/p/RouteCode_1/',
    'https://www.instagram.com/x/%2E%2E/p/RouteCode_1/',
    'https://www.instagram.com//p/RouteCode_1/',
    'https://www.instagram.com/p//RouteCode_1/',
    'https://www.instagram.com/p/RouteCode_1//',
    'https://www.instagram.com\\p\\RouteCode_1/',
    ` ${post}`,
    `${post}\n`,
    'https://fixture@www.instagram.com/p/RouteCode_1/',
    'https://fixture:private@www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com:444/p/RouteCode_1/',
    'https://www.instagram.com.evil.test/p/RouteCode_1/',
    'http://www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
    'https://www.instagram.com/p/routecode_1/',
    'https://www.instagram.com/p/OtherCode/',
    'https://www.instagram.com/p/RouteCode_1/extra/',
    'https://www.instagram.com/story/RouteCode_1/',
    'https://www.instagram.com/p/%52outeCode_1/',
    'https://www.instagram.com/',
  ];
  for (const observed of cases) {
    const f = await fixture();
    f.contents.address = observed;
    const loads = committedReload(f);
    const facts = [];
    await assert.rejects(
      f.invoke(f.request('reload', { url: post }), (value) => facts.push(value)),
      (error) => error.code === 'navigation_failed',
      observed,
    );
    assert.deepEqual(loads, []);
    assert.deepEqual(facts, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: requested display state and malformed routes remain forbidden', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    `${post}?img_index=2`,
    `${post}#slide2`,
    `${post}?`,
    `${post}#`,
    'https://www.instagram.com/x/../p/RouteCode_1/',
    'https://www.instagram.com/%2e/p/RouteCode_1/',
    'https://fixture@www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com:444/p/RouteCode_1/',
    'https://www.instagram.com//p/RouteCode_1/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
  ];
  for (const requested of cases) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f);
    await assert.rejects(
      f.invoke(f.request('reload', { url: requested })),
      (error) => error.code === 'navigation_failed',
      requested,
    );
    assert.deepEqual(loads, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: post-load identity accepts observed aliases only after a fresh document', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  for (const finalAddress of [
    `${post}?img_index=1#slide`,
    'https://instagram.com/reel/RouteCode_1/',
  ]) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f, finalAddress);
    assert.equal(await f.invoke(f.request('reload', { url: post })), 'reload_scheduled');
    assert.deepEqual(loads, [post]);
    assert.equal(f.contents.crashes, 0);
  }
  for (const finalAddress of [
    'https://www.instagram.com/p/OtherCode/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
    'https://www.instagram.com/x/../p/RouteCode_1/',
  ]) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f, finalAddress);
    await assert.rejects(
      f.invoke(f.request('reload', { url: post })),
      (error) => error.code === 'navigation_failed',
    );
    assert.deepEqual(loads, [post]);
    assert.equal(f.contents.crashes, 0);
  }
  const f = await fixture();
  f.contents.address = `${post}?img_index=2`;
  let loads = 0;
  f.contents.replace = () => {
    loads++;
    f.contents.emit('did-start-navigation', {
      isMainFrame: true,
      isSameDocument: false,
      url: post,
    });
    f.contents.emit('did-finish-load');
    return Promise.resolve('reload_started');
  };
  await assert.rejects(
    f.invoke(f.request('reload', { url: post })),
    (error) => error.code === 'timeout',
  );
  assert.equal(loads, 1, 'accepting an alias must retain the fresh-document epoch requirement');
  assert.equal(f.contents.crashes, 1, 'an unproven commit retains the unknown-mutation fuse');
});

const reloadEvents = [
  'did-start-navigation',
  'did-finish-load',
  'did-fail-load',
  'destroyed',
  'render-process-gone',
];
const listenerCounts = (contents) => reloadEvents.map((event) => contents.listenerCount(event));

test('reload lifecycle: only a fresh main-frame navigation and exact acknowledgment complete the command', async () => {
  for (const boundary of ['success', 'wrong_frame', 'wrong_ack', 'superseded']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: false,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_SUBFRAME', 'PRIVATE_URL', false);
      f.contents.emit('did-finish-load');
      if (boundary !== 'wrong_frame') {
        f.contents.emit('did-start-navigation', {
          isMainFrame: true,
          isSameDocument: false,
          url: profile,
        });
        f.contents.emit('did-start-navigation', {
          isMainFrame: true,
          isSameDocument: true,
          url: profile,
        });
        if (boundary === 'superseded')
          f.contents.emit('did-start-navigation', {
            isMainFrame: true,
            isSameDocument: false,
            url: profile,
          });
        f.contents.emit('did-navigate', {}, profile);
        f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_SUBFRAME', 'PRIVATE_URL', false);
        f.contents.emit('did-finish-load');
      }
      return Promise.resolve(boundary === 'wrong_ack' ? 'unclassified' : 'reload_started');
    };
    const work = f.invoke(f.request('reload', { url: profile }), (value) => facts.push(value));
    if (boundary === 'success') assert.equal(await work, 'reload_scheduled');
    else
      await assert.rejects(
        work,
        (error) => error.code === (boundary === 'wrong_frame' ? 'timeout' : 'navigation_failed'),
      );
    assert.equal(f.contents.crashes, boundary === 'success' ? 0 : 1);
    assert.deepEqual(facts, []);
    assert.deepEqual(listenerCounts(f.contents), before, boundary);
  }
});

test('reload lifecycle: native failure and destruction clean up before any later event', async () => {
  for (const boundary of ['native_failure', 'destroyed']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      if (boundary === 'destroyed') f.contents.close();
      else f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_NATIVE_ERROR', 'PRIVATE_URL', true);
      return Promise.resolve('reload_started');
    };
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile }), (value) => {
        assert.equal(f.contents.crashes, 0);
        facts.push(value);
      }),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(facts.length, boundary === 'native_failure' ? 1 : 0);
    if (facts.length) {
      assert.equal(facts[0].reason, 'load_rejected');
      assert.equal(facts[0].nativeError, -105);
      assert.doesNotMatch(JSON.stringify(facts), /PRIVATE/);
    }
    assert.equal(f.contents.crashes, boundary === 'destroyed' ? 0 : 1);
    assert.deepEqual(listenerCounts(f.contents), before, boundary);
    f.contents.emit('did-fail-load', {}, -3, 'PRIVATE_LATE_ERROR', 'PRIVATE_URL', true);
    assert.equal(facts.length, boundary === 'native_failure' ? 1 : 0);
  }
});

test('reload lifecycle: unknown acknowledgment and cancellation retain the quarantine fuse and remove listeners', async () => {
  for (const cancelled of [false, true]) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const pending = deferred();
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-navigate', {}, profile);
      f.contents.emit('did-finish-load');
      return pending.promise;
    };
    const work = f.invoke(f.request('reload', { url: profile }), (value) => facts.push(value));
    if (cancelled) f.controller.abort();
    await assert.rejects(work, (error) => error.code === (cancelled ? 'cancelled' : 'timeout'));
    assert.equal(f.contents.crashes, 1);
    assert.deepEqual(listenerCounts(f.contents), before);
    pending.reject(privateFailure(-3).error);
    await Promise.resolve();
    f.contents.emit('did-fail-load', {}, -3, 'PRIVATE_LATE_ERROR', 'PRIVATE_URL', true);
    assert.deepEqual(facts, []);
  }
});

test('reload dispatch: changed page ownership or an expired script never mutates the document', async () => {
  for (const boundary of ['route', 'deadline']) {
    const f = await fixture();
    let mutations = 0;
    const before = listenerCounts(f.contents);
    f.contents.replace = (_url, script) =>
      Promise.resolve(
        runInNewContext(script, {
          Date: { now: () => (boundary === 'deadline' ? Number.MAX_SAFE_INTEGER : Date.now()) },
          location: {
            href: boundary === 'route' ? `${profile}foreign` : profile,
            replace: () => mutations++,
          },
        }),
      );
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile })),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(mutations, 0);
    assert.equal(f.contents.crashes, 1);
    assert.deepEqual(listenerCounts(f.contents), before);
  }
});

test('reload dispatch: only an exact canonical post entry is tagged with opaque state and the same deadline', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  for (const boundary of ['post', 'query', 'profile', 'expired_during_tag', 'tag_refused']) {
    const f = await fixture();
    const requested = boundary === 'profile' ? profile : post;
    f.contents.address = boundary === 'query' ? `${post}?img_index=2` : requested;
    const opaqueState = { fixture: 'opaque_state' };
    const tags = [];
    let navigations = 0,
      clock = Date.now();
    const location = {
      href: f.contents.address,
      replace(url) {
        navigations++;
        this.href = url;
        f.contents.address = url;
        f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
        f.contents.emit('did-navigate', {}, url);
        f.contents.emit('did-finish-load');
      },
    };
    const history = {
      state: opaqueState,
      replaceState(state, title, url) {
        assert.equal(
          state,
          opaqueState,
          'the page-owned state is passed through without inspection or serialization',
        );
        assert.equal(title, '');
        tags.push(url);
        if (boundary !== 'tag_refused') {
          location.href = url;
          f.contents.address = url;
          f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true, url });
        }
        if (boundary === 'expired_during_tag') clock = Number.MAX_SAFE_INTEGER;
      },
    };
    f.contents.replace = (_url, script) =>
      Promise.resolve(runInNewContext(script, { location, history, Date: { now: () => clock } }));
    const work = f.invoke(f.request('reload', { url: requested }));
    const refused = ['expired_during_tag', 'tag_refused'].includes(boundary);
    if (refused) await assert.rejects(work, (error) => error.code === 'navigation_failed');
    else assert.equal(await work, 'reload_scheduled');
    assert.deepEqual(tags, ['query', 'profile'].includes(boundary) ? [] : [`${post}?img_index=1`]);
    assert.equal(
      navigations,
      refused ? 0 : 1,
      'no fresh navigation may follow an expired or unconfirmed tag',
    );
    assert.equal(f.contents.crashes, refused ? 1 : 0);
  }
});

test('reload completion: changed invocation, generation or closed ownership refuses the finished document', async () => {
  for (const boundary of ['invocation', 'generation', 'closed']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-navigate', {}, profile);
      if (boundary === 'closed') f.browser.open = false;
      else f.browser[boundary]++;
      f.contents.emit('did-finish-load');
      return Promise.resolve('reload_started');
    };
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile })),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(
      f.contents.crashes,
      0,
      'the finished navigation has no ambiguous pending mutation',
    );
    assert.deepEqual(listenerCounts(f.contents), before);
  }
});

test('a page that ended by itself does not lock the browser', async () => {
  const f = await fixture();
  // Electron tells the end once, and crashing it again tells nothing.
  f.contents.crashed = true;
  f.contents.emit('render-process-gone');
  f.contents.forcefullyCrashRenderer = () => f.contents.crashes++;
  f.contents.load = () => Promise.reject(new Error('ERR_FAILED'));
  await assert.rejects(
    f.invoke(f.request('navigate', { url: profile })),
    (error) => error.code === 'navigation_failed',
  );
  assert.equal(f.contents.crashes, 0);
  assert.equal(f.browser.quarantined, false);
  f.browser.dispose();
});

test('known unavailable frames are refused before dispatch without quarantining safe replacement', async () => {
  for (const boundary of ['destroyed', 'detached', 'empty_idle']) {
    const f = await fixture();
    f.contents.frameDestroyed = boundary === 'destroyed';
    f.contents.frameDetached = boundary === 'detached';
    if (boundary === 'empty_idle') f.contents.address = '';
    let executions = 0;
    f.contents.evaluate = () => {
      executions++;
      return Promise.reject(privateFailure().error);
    };
    const facts = [];
    await assert.rejects(
      f.invoke(f.request('evaluate', { script: 'must_not_execute' }), (value) => facts.push(value)),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(executions, 0, 'a known unavailable document cannot admit an engine script');
    assert.equal(f.contents.crashes, 0, 'a terminated context must not be crashed again');
    assert.equal(facts.length, 1);
    assert.equal(facts[0].reason, 'execution_rejected');
    assert.equal(f.browser.quarantined, false);
    const original = f.browser.contents;
    assert.equal(await f.invoke(f.request('replace', {previous_generation: 1}, 2)), 'replaced');
    assert.notEqual(f.browser.contents, original);
    await new Promise(setImmediate);
    assert.equal(original.isDestroyed(), true);
    assert.equal(f.browser.quarantined, false);
    f.browser.dispose();
  }
  for (const boundary of ['empty_loading', 'contents_only_empty', 'frame_only_empty', 'committed_blank']) {
    const f = await fixture();
    if (boundary === 'empty_loading' || boundary === 'contents_only_empty') f.contents.address = '';
    if (boundary === 'empty_loading') f.contents.loading = true;
    if (boundary === 'contents_only_empty')
      Object.defineProperty(f.contents.mainFrame, 'url', {get: () => profile});
    if (boundary === 'frame_only_empty')
      Object.defineProperty(f.contents.mainFrame, 'url', {get: () => ''});
    if (boundary === 'committed_blank') f.contents.address = 'about:blank';
    let executions = 0;
    f.contents.evaluate = () => { executions++; return Promise.resolve('ready'); };
    assert.equal(await f.invoke(f.request('evaluate', {script: 'admitted_document'})), 'ready');
    assert.equal(executions, 1, boundary);
    assert.equal(f.contents.crashes, 0);
    assert.equal(f.browser.quarantined, false);
    f.browser.dispose();
  }
});

test('a page that never tells its end is given up for a new one, and only one that stays keeps the lock', async () => {
  for (const kind of ['silent', 'not_begun', 'stays']) {
    const f = await fixture();
    const original = f.contents;
    original.evaluate = () => new Promise(() => {});
    original.forcefullyCrashRenderer = () => original.crashes++;
    if (kind === 'not_begun') original.process = 0;
    if (kind === 'stays') original.close = () => {};
    const began = performance.now();
    await assert.rejects(
      f.invoke(f.request('evaluate', { script: 'pending' })),
      (error) => error.code === 'timeout',
    );
    if (kind === 'not_begun') assert.ok(performance.now() - began < 2000, 'nothing to wait for');
    assert.equal(original.crashes, 1);
    assert.equal(f.browser.quarantined, kind === 'stays');
    const next = f.invoke(f.request('replace', { previous_generation: 1 }, 2));
    if (kind === 'stays') await assert.rejects(next, (error) => error.code === 'unavailable');
    else {
      assert.equal(original.isDestroyed(), true);
      assert.equal(await next, 'replaced');
      assert.notEqual(f.browser.contents, original);
    }
    f.browser.dispose();
  }
});

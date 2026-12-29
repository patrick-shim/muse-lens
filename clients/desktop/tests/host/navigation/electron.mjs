// Electron with the browser of the app and one case, begun by `run.mjs`.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { X509Certificate, randomUUID } from 'node:crypto';
import {
  blocker, challengeRoute, coldInitializationCases, controlURL, deadline, deferred, engineScript,
  hiddenViewMinimizedCase, historyCase, historyCases, loginRoute, membershipNetworkCase,
  networkRateLimitCase, nextPost, post, profile, queriedPost, summaryCase, tileImage, until,
} from './fixtures.mjs';
import { cold, profileCommit, hiddenView, minimized, uncommitted, committed } from './opening.mjs';
import { roundTrip, membershipDiagnostics, scroll } from './list.mjs';
import { membershipNetwork, networkRateLimit, httpRateLimit } from './blocked.mjs';
import { directWorklist, replacementDirect, settlement, carouselReload } from './again.mjs';
import { openPost } from './post.mjs';
import { summary } from './dialog.mjs';
import { splitNext } from './split-next.mjs';
import { sharedPost } from './shared-post.mjs';
import { sharedSummary } from './shared-summary.mjs';
import { sharedParts } from './shared-parts.mjs';
import { pages } from './pages.mjs';

/** The cases of a post begin on the list. */
const onPost = (look) => async (world) => {
  await openPost(world);
  await look(world);
};
/** What is done in each case. */
const cases = {
  committed,
  uncommitted,
  anchor: openPost,
  minimized,
  [hiddenViewMinimizedCase]: hiddenView,
  ...Object.fromEntries(coldInitializationCases.map((name) => [name, cold])),
  'carousel-reload': onPost(carouselReload),
  scroll,
  'membership-diagnostics': membershipDiagnostics,
  'split-next': onPost(splitNext),
  'shared-canonical': onPost(async (world) => {
    const shared = await sharedParts(world);
    await sharedPost(world, shared);
    await sharedSummary(world, shared);
  }),
  [summaryCase]: onPost(summary),
  settlement,
  'direct-worklist': directWorklist,
  'replacement-direct': replacementDirect,
  'http-rate-limit': httpRateLimit,
  [networkRateLimitCase]: networkRateLimit,
  [membershipNetworkCase]: membershipNetwork,
  'profile-commit': profileCommit,
  ...Object.fromEntries(historyCases.map(([name]) => [name, roundTrip])),
};

async function electronCase({ app, BrowserWindow, protocol, session }) {
  const harness = process.env['MUSELENS_NAVIGATION_LOADING_HARNESS'];
  const caseName = process.env['MUSELENS_NAVIGATION_LOADING_CASE'];
  const networkRateLimit = caseName === networkRateLimitCase;
  const membershipNetwork = caseName === membershipNetworkCase;
  const coldInitialization = coldInitializationCases.includes(caseName);
  const networkFixture = networkRateLimit || membershipNetwork || coldInitialization;
  const historyVariant = historyCase(caseName);
  const directCase = ['direct-worklist', 'replacement-direct'].includes(caseName);
  /** What the cases share, and what changes while one goes on. */
  const world = {};
  const minimizedCase =
    !!historyVariant ||
    [
      'minimized',
      hiddenViewMinimizedCase,
      ...coldInitializationCases,
      'carousel-reload',
      'scroll',
      'split-next',
      'shared-canonical',
      summaryCase,
      'settlement',
      'direct-worklist',
      'replacement-direct',
      'http-rate-limit',
      networkRateLimitCase,
      membershipNetworkCase,
      'profile-commit',
    ].includes(caseName);
  assert(harness);
  assert(Object.hasOwn(cases, caseName));
  // Electron would open a window for it on the desktop of whoever runs this, and wait there.
  for (const event of ['uncaughtException', 'unhandledRejection'])
    process.on(event, (error) => {
      console.error(error);
      app.exit(3);
    });
  process.umask(0o077);
  app.setName('MuseLens isolated navigation loading check');
  app.setPath('userData', join(harness, 'userData'));
  app.setPath('sessionData', join(harness, 'sessionData'));
  app.setPath('crashDumps', join(harness, 'crashes'));
  app.setAppLogsPath(join(harness, 'logs'));
  if (minimizedCase)
    protocol.registerSchemesAsPrivileged([
      {
        scheme: 'app',
        privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true },
      },
    ]);
  else app.setActivationPolicy?.('prohibited');
  // Bars that take room, as on Windows, would change the sizes that the cases expect.
  app.commandLine.appendSwitch('hide-scrollbars');
  app.commandLine.appendSwitch('disable-background-networking');
  app.commandLine.appendSwitch('disable-component-update');
  app.commandLine.appendSwitch('disable-sync');
  app.commandLine.appendSwitch('no-proxy-server');
  // The pages of the other cases come from memory, so they need to find nobody.
  if (!networkFixture) app.commandLine.appendSwitch('host-resolver-rules', 'MAP * ^NOTFOUND');
  if (networkFixture) {
    const port = Number(process.env['MUSELENS_NAVIGATION_LOADING_TLS_PORT']);
    assert(Number.isInteger(port) && port >= 1024 && port <= 65535);
    app.commandLine.appendSwitch(
      'host-resolver-rules',
      `MAP www.instagram.com 127.0.0.1:${port}, MAP * ^NOTFOUND`,
    );
    app.commandLine.appendSwitch('disable-quic');
  }

  let window, browser, isolated, control;
  // Windows gives a minimized window no inside.
  const room = () => (process.platform === 'win32' ? window.getNormalBounds() : window.getContentBounds());
  let release;
  const result = { case: caseName, closed: false, stage: 'ready', navigationEvents: [] };
  const watchdog = setTimeout(async () => {
    result.failure = 'watchdog';
    await writeFile(join(harness, 'result.json'), JSON.stringify(result), { mode: 0o600 });
    app.exit(2);
  }, caseName === summaryCase ? 35_000 : 20_000);
  // This fixture owns shutdown: native window teardown must not quit Electron
  // before its bounded final evidence has finished writing.
  app.on('window-all-closed', () => undefined);
  try {
    await app.whenReady();
    if (!minimizedCase) app.dock?.hide();
    session.defaultSession.webRequest.onBeforeRequest(
      { urls: ['<all_urls>'] },
      (_details, callback) => callback({ cancel: true }),
    );
    result.stage = 'import';
    const { BrowserHost, NavigationRateLimitObserver, requestFrame } = await import(
      pathToFileURL(join(harness, 'browser.mjs')).href
    );
    isolated = coldInitialization
      ? session.fromPartition(`persist:navigation-loading-${randomUUID()}`)
      : session.fromPartition(`navigation-loading-${randomUUID()}`, { cache: false });
    result.stage = 'session';
    assert.equal(isolated.isPersistent(), coldInitialization);
    if (coldInitialization) {
      const path = isolated.getStoragePath();
      assert.equal(typeof path, 'string');
      assert(path.startsWith(join(harness, 'sessionData') + sep) ||
        path.startsWith(join(harness, 'userData') + sep));
      result.sessionPersistent = true;
      result.sessionStorageOwned = true;
    } else assert.equal(isolated.getStoragePath(), null);
    if (networkFixture) {
      const fingerprint = process.env['MUSELENS_NAVIGATION_LOADING_TLS_CERT'];
      assert.match(fingerprint, /^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/);
      isolated.setCertificateVerifyProc(({ hostname, certificate }, done) => {
        let matched = false;
        try {
          matched =
            hostname === 'www.instagram.com' &&
            new X509Certificate(certificate.data).fingerprint256 === fingerprint;
        } catch {
          /* No other certificate is admitted by this fixture. */
        }
        done(matched ? 0 : -2);
      });
    }
    if (minimizedCase) {
      control = session.fromPartition(`navigation-minimized-control-${randomUUID()}`, {
        cache: false,
      });
      assert.equal(control.isPersistent(), false);
      control.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (details, callback) =>
        callback({ cancel: details.url !== controlURL }),
      );
      await control.protocol.handle('app', (incoming) => {
        assert.equal(incoming.url, controlURL);
        return new Response(
          '<!doctype html><meta charset="utf-8"><title>Isolated control fixture</title><main>Isolated minimized startup check</main>',
          {
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'Content-Security-Policy': "default-src 'none'",
              'Cache-Control': 'no-store',
            },
          },
        );
      });
    }
    // HTTPS fixtures use in-memory responses or the exact pinned loopback endpoint.
    world.denied = 0;
    world.profileRequests = 0;
    world.postRequests = 0;
    isolated.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (details, callback) => {
      if (networkFixture) {
        if (coldInitialization && details.url === 'about:blank') {
          callback({ cancel: false });
          return;
        }
        const permitted = (coldInitialization ? details.url === post :
          details.url === post || (membershipNetwork && /^https:\/\/www\.instagram\.com\/(?:p\/Membership(?:404|410|429|500|Login)\/|accounts\/login\/)$/.test(details.url))) && details.resourceType === 'mainFrame';
        if (coldInitialization && permitted) world.postRequests++;
        if (!permitted) world.denied++;
        callback({ cancel: !permitted });
        return;
      }
      const permitted =
        [
          profile,
          post,
          queriedPost,
          ...(directCase || caseName === 'http-rate-limit'
            ? [nextPost]
            : []),
          ...(['direct-worklist', 'profile-commit'].includes(caseName)
            ? [loginRoute, challengeRoute]
            : []),
          blocker,
          'about:blank',
          ...(caseName === 'membership-diagnostics' ? [tileImage(200), tileImage(80)] : []),
        ].includes(details.url) ||
        (['split-next', 'shared-canonical', summaryCase].includes(caseName) &&
          details.url.startsWith('blob:https://www.instagram.com/'));
      if (!permitted) world.denied++;
      callback({ cancel: !permitted });
    });
    const requested = deferred();
    const profileRequested = deferred();
    const held = deferred();
    world.directHold = null;
    world.directResource = null;
    world.profileCommitRound = null;
    const profileCommitRounds = [];
    world.released = false;
    release = () => {
      world.released = true;
      held.resolve();
      world.directHold?.resume.resolve();
      world.directResource?.resume.resolve();
      for (const round of profileCommitRounds) {
        round.headers.resolve();
        round.resources.resolve();
      }
    };
    world.desktopVariant = caseName === 'shared-canonical' ? 'twoAuthors:canonical' : 'carousel';
    world.summaryVariant = caseName === summaryCase ? 'delayed' : 'valid';
    world.redirectDirectPost = false;
    world.redirectDirectRoute = null;
    world.directResponse429 = false;
    world.ownershipGridStatus = 200;
    world.delayDirectTarget = false;
    const historyDestination = historyVariant?.[2] ? queriedPost : post;
    Object.assign(world, {
      caseName, historyVariant, historyDestination, profileRequested, held, requested, directCase, result,
    });
    if (!networkFixture) await isolated.protocol.handle('https', await pages(world));
    window = new BrowserWindow({
      width: 1320,
      height: minimizedCase ? 900 : 960,
      // The cases need their full size, also on the small screen of a test computer.
      enableLargerThanScreen: true,
      show: false,
      focusable: minimizedCase,
      paintWhenInitiallyHidden: true,
      webPreferences: {
        session: control ?? isolated,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        backgroundThrottling: false,
      },
    });
    const patches = [];
    browser = new BrowserHost(window, isolated, (patch) => patches.push(patch));
    result.stage = 'navigation';
    browser.setViewport({
      x: 0,
      y: 0,
      width: 1000,
      height: caseName === 'shared-canonical' ? 354 : 720,
      visible: true,
    });
    // Every case works in the page that is drawn by itself.
    browser.beginInvocation();
    world.contents = browser.contents;
    await browser.place.preparing;
    const unsent = (page) => ['', 'about:blank'].includes(page.getURL());
    const sizeOf = (page) => {
      const { width, height } = BrowserWindow.fromWebContents(page.contents).getContentBounds();
      return { width, height };
    };
    world.focusEvents = 0;
    let hiddenViewObject, hiddenViewContents, hiddenViewBounds, hiddenViewDocument;
    window.on('focus', () => world.focusEvents++);
    if (minimizedCase) {
      for (const event of [
        'minimize',
        'restore',
        'maximize',
        'unmaximize',
        'hide',
        'show',
        'focus',
        'blur',
        'resize',
      ])
        window.on(event, () => browser.layout());
      result.stage = 'control-load';
      await window.loadURL(controlURL);
      assert.equal(unsent(world.contents), true);
      result.stage = 'initial-minimize';
      window.showInactive();
      window.minimize();
      await app.dock?.hide();
      await until(
        () => window.isMinimized() && !window.isFocused(),
        3000,
        'initial native minimization',
      );
      await new Promise((resolve) => setTimeout(resolve, 100));
      if (caseName === hiddenViewMinimizedCase) {
        result.stage = 'route-presentation-hides-native-view';
        hiddenViewObject = browser.place;
        hiddenViewContents = browser.contents;
        hiddenViewBounds = sizeOf(browser.place);
        hiddenViewDocument = browser.document;
        assert(hiddenViewBounds.width > 0 && hiddenViewBounds.height > 0);
        assert(!browser.place.contents.isDestroyed());
        assert.equal(browser.drawn.viewport.visible, true);
        assert.equal(browser.setViewport({x:0,y:0,width:1000,height:720,visible:false}), true);
        assert.equal(browser.drawn.viewport.visible, false);
        assert.deepEqual(sizeOf(browser.place), hiddenViewBounds);
        assert.equal(browser.contents, hiddenViewContents);
        assert.equal(browser.contents.getBackgroundThrottling(), false);
        result.hiddenViewRestored=false;
        window.on('restore',()=>{result.hiddenViewRestored=true});
      }
      result.beforeNavigationPresentation = {
        minimized: window.isMinimized(),
        visible: window.isVisible(),
        focused: window.isFocused(),
        anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
        focusEvents: world.focusEvents,
        remoteURLEmpty: unsent(world.contents),
      };
      assert.equal(result.beforeNavigationPresentation.minimized, true);
      assert.equal(result.beforeNavigationPresentation.focused, false);
      assert.equal(result.beforeNavigationPresentation.anyFocusedWindow, false);
      assert.equal(world.focusEvents, 0);
    }
    let coldView, coldContents, coldBounds, coldInitialDocument;
    world.coldRestored = false;
    if (coldInitialization) {
      result.stage = 'cold-persistent-initial-document';
      result.initialURLEmpty = unsent(world.contents);
      assert.equal(result.initialURLEmpty, true);
      coldView = browser.place;
      coldContents = world.contents;
      coldBounds = sizeOf(browser.place);
      coldInitialDocument = browser.document;
      assert(coldBounds.width > 0 && coldBounds.height > 0);
      assert(!coldView.contents.isDestroyed());
      assert.equal(world.contents.getBackgroundThrottling(), false);
      window.on('restore', () => { world.coldRestored = true; });
      result.coldCommands = [];
      result.beforeOwnedNavigation = {
        document: browser.document,
        urlEmpty: unsent(world.contents),
        profileRequests: world.profileRequests,
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents: world.focusEvents,
      };
      assert.equal(world.profileRequests, 0);
      assert.equal(browser.contents, coldContents);
      assert.equal(browser.place, coldView);
      assert.deepEqual(sizeOf(browser.place), coldBounds);
      assert.equal(window.isMinimized(), true);
      assert.equal(window.isFocused(), false);
      assert.equal(world.focusEvents, 0);
    }
    let id = 0;
    world.generation = 1;
    const invoke = (
      op,
      args,
      timeout = 0.75,
      requestGeneration = world.generation,
      signal = new AbortController().signal,
    ) => {
      if (caseName === 'profile-commit') {
        result.profileCommands ??= [];
        result.profileCommands.push(op);
      }
      if (caseName === 'replacement-direct') {
        result.recoveryCommands ??= [];
        result.recoveryCommands.push({ op, generation: requestGeneration });
      }
      if (coldInitialization) result.coldCommands.push(op);
      return browser.handle(
        requestFrame({
          v: 1,
          type: 'request',
          id: ++id,
          generation: requestGeneration,
          op,
          args,
          timeout,
        }),
        signal,
      );
    };
    const statusScript =
      caseName !== 'committed'
        ? await engineScript('page_status_script')
        : '';
    if (coldInitialization) {
      browser.beginInvocation();
      assert.equal(await invoke('begin', {profile: 'loading_fixture'}), 'blank');
      result.stage = 'cold-persistent-pre-entry-status';
      const started = performance.now();
      assert.equal(unsent(world.contents), true);
      assert.equal(world.contents.isLoadingMainFrame(), false);
      await assert.rejects(invoke('evaluate', {script: statusScript}), {code: 'navigation_failed'});
      assert.equal(browser.quarantined, false);
      const original = world.contents;
      const oldView = browser.place;
      assert.equal(await invoke('replace', {previous_generation: world.generation}, 2, world.generation + 1), 'replaced');
      world.generation++;
      world.contents = browser.contents;
      await browser.place.preparing;
      assert.notEqual(world.contents, original);
      assert.notEqual(browser.place, oldView);
      await until(() => oldView.contents.isDestroyed(), 1000, 'the end of the old page');
      assert.equal(world.contents.session, isolated);
      assert.equal(browser.quarantined, false);
      coldView = browser.place;
      coldContents = world.contents;
      assert.deepEqual(sizeOf(coldView), coldBounds);
      result.preEntryStatus = {code: 'navigation_failed', replacements: 1, quarantined: false};
      result.preEntryStatus.elapsedMs = Math.round(performance.now() - started);
      assert(result.preEntryStatus.elapsedMs < 750);
      result.beforeDirectPost = {
        generation: world.generation, document: browser.document, urlEmpty: unsent(world.contents),
        profileRequests: world.profileRequests, postRequests: world.postRequests,
      };
      assert.equal(world.profileRequests, 0);
      assert.equal(world.postRequests, 0);
    }
    world.rendererGone = 0;
    browser.contents.on('render-process-gone', () => world.rendererGone++);
    browser.contents.on('did-start-navigation', (details) => {
      if (details.isMainFrame)
        result.navigationEvents.push({ event: 'start', requestedProfile: details.url === profile });
    });
    browser.contents.on('did-fail-load', (_event, code, _description, url, main) => {
      if (main)
        result.navigationEvents.push({ event: 'fail', code, requestedProfile: url === profile });
    });
    const committed = deferred();
    browser.contents.on('did-navigate', (_event, url) => {
      result.navigationEvents.push({ event: 'commit', requestedProfile: url === profile });
      if (url === (coldInitialization ? post : profile)) committed.resolve();
    });
    const finished = deferred();
    browser.contents.once('did-finish-load', () => finished.resolve());
    if (!coldInitialization) {
      result.initialURLEmpty = unsent(browser.contents);
      assert.equal(result.initialURLEmpty, true);
    }
    if (!coldInitialization) {
      browser.beginInvocation();
      assert.match(await invoke('begin', { profile: 'loading_fixture' }), /^(ready|blank)$/);
    }
    const navigationStartedAt = Date.now();
    world.initialNavigationAcknowledged = false;
    const initialNavigation = invoke(
      'navigate',
      {
        url:
          caseName === 'replacement-direct'
            ? nextPost
            : networkFixture ||
                directCase ||
                ['http-rate-limit', 'profile-commit'].includes(caseName)
              ? post
              : profile,
      },
      caseName === 'uncommitted' || networkFixture || caseName === hiddenViewMinimizedCase ? 5 : 0.75,
    ).then((value) => {
      world.initialNavigationAcknowledged = true;
      return value;
    });
    if (caseName !== 'uncommitted') assert.equal(await initialNavigation, 'started');
    Object.assign(world, {
      committed, finished, browser, coldContents, coldView, sizeOf, coldBounds, window, BrowserWindow,
      invoke, profileCommitRounds, statusScript, hiddenViewDocument, hiddenViewContents, hiddenViewObject,
      hiddenViewBounds, room, unsent, release, initialNavigation, patches, navigationStartedAt,
      NavigationRateLimitObserver,
    });
    await cases[caseName](world);
    result.rendererGone = world.rendererGone;
    result.deniedRequests = world.denied;
    result.electron = process.versions.electron;
    result.chromium = process.versions.chrome;
    result.windowHidden = !window.isVisible() && !window.isFocused();
  } catch (error) {
    if (coldInitialization && error instanceof assert.AssertionError) {
      const line = /navigation\/\w+\.mjs:(\d+):/.exec(error.stack ?? '');
      result.coldAssertion = {
        sourceLine: line ? Number(line[1]) : null,
        actual: ['boolean', 'number'].includes(typeof error.actual) ? error.actual : null,
        expected: ['boolean', 'number'].includes(typeof error.expected) ? error.expected : null,
      };
    }
    if (caseName === 'direct-worklist' && world.contents && !world.contents.isDestroyed())
      result.directFailureContext = {
        loading: world.contents.isLoadingMainFrame(),
        initialRoute: world.contents.getURL() === post,
        nextRoute: world.contents.getURL() === nextPost,
        document: browser?.document,
        generation: browser?.generation,
        open: browser?.open,
      };
    if (['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code))
      result.adapterFault = error.code;
    if (process.env['MUSELENS_NAVIGATION_LOADING_ERRORS']) result.error = String(error?.stack ?? error);
    result.failure = error instanceof assert.AssertionError ? 'assertion' : 'fixture';
  } finally {
    result.failedStage = result.failure ? result.stage : undefined;
    result.stage = 'cleanup';
    release?.();
    if (browser) {
      await browser.endInvocation();
      if (coldInitialization) result.observerReleased =
        world.contents.debugger.listenerCount('message') === 0 &&
        world.contents.debugger.listenerCount('detach') === 0;
      browser.dispose();
    }
    if (window && !window.isDestroyed()) window.destroy();
    if (isolated) {
      await deadline(isolated.closeAllConnections(), 2000, 'connection cleanup');
      if (networkFixture) isolated.setCertificateVerifyProc(null);
      else isolated.protocol.unhandle('https');
      isolated.webRequest.onBeforeRequest(null);
    }
    if (control) {
      await deadline(control.closeAllConnections(), 2000, 'control connection cleanup');
      control.protocol.unhandle('app');
      control.webRequest.onBeforeRequest(null);
    }
    result.closed = (!window || window.isDestroyed()) && (!world.contents || world.contents.isDestroyed());
    result.stage = 'closed';
    await writeFile(join(harness, 'result.json'), JSON.stringify(result), { mode: 0o600 });
    clearTimeout(watchdog);
    app.exit(result.failure ? 1 : 0);
  }
}

// Electron emits ready only after its entry module finishes evaluating.
void electronCase(await import('electron'));

// How the first page opens: loading, committed, minimized, hidden, and in a browser that is new.
import assert from 'node:assert/strict';
import { deadline, deferred, expectedFacts, post, profile, script, until } from './fixtures.mjs';

export async function cold(world) {
  const {
    result, committed, finished, browser, coldContents, coldView, sizeOf, coldBounds, window,
    BrowserWindow, invoke,
  } = world;
  result.stage = 'cold-persistent-direct-post-commit';
  await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'cold persistent direct post commit');
  result.postAtLoadCompletion = {
    document: browser.document,
    requestedPost: world.contents.getURL() === post,
    frameRequestedPost: world.contents.mainFrame.url === post,
    loading: world.contents.isLoadingMainFrame(),
    httpStatus: browser.response?.status ?? null,
  };
  await until(() => !world.contents.isLoadingMainFrame(), 1000, 'post native load settlement');
  assert.equal(world.initialNavigationAcknowledged, true);
  assert.equal(browser.document, result.beforeDirectPost.document + 1);
  assert.equal(world.contents.getURL(), post);
  assert.equal(world.contents.mainFrame.url, post);
  assert.equal(world.contents.isLoadingMainFrame(), false);
  assert.equal(world.contents.mainFrame.isDestroyed(), false);
  assert.equal(world.contents.mainFrame.detached, false);
  assert.equal(browser.response?.status, 200);
  assert.equal(browser.contents, coldContents);
  assert.equal(browser.place, coldView);
  assert.deepEqual(sizeOf(browser.place), coldBounds);
  assert(!coldView.contents.isDestroyed());
  result.coldInitialization = {
    acknowledged: true,
    document: browser.document,
    httpStatus: browser.response.status,
    contentsRetained: browser.contents === coldContents,
    viewRetained: browser.place === coldView,
    boundsRetained: true,
    nativeViewVisible: browser.drawn.viewport.visible,
    profileRequests: world.profileRequests,
    postRequests: world.postRequests,
    network: browser.rateLimitObserver?.pending(post) ?? null,
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
    focusEvents: world.focusEvents,
    restored: world.coldRestored,
  };
  assert.equal(world.profileRequests, 0);
  assert.equal(world.postRequests, 1);
  assert.equal(world.denied, 0);
  assert.equal(result.coldInitialization.network?.requestObserved, true);
  assert.equal(result.coldInitialization.network?.responseObserved, true);
  assert.equal(window.isMinimized(), true);
  assert.equal(window.isFocused(), false);
  assert.equal(world.focusEvents, 0);
  assert.equal(world.coldRestored, false);
  assert.equal(await invoke('close', {}), 'closed');
  assert.deepEqual(result.coldCommands, ['begin', 'evaluate', 'replace', 'navigate', 'close']);
}

export async function profileCommit(world) {
  const { profileCommitRounds, invoke, statusScript, window, result, browser } = world;
  const freshRound = (kind) => {
    const round = {
      kind,
      requested: deferred(),
      headers: deferred(),
      resourceRequested: deferred(),
      resources: deferred(),
    };
    world.profileCommitRound = round;
    profileCommitRounds.push(round);
    return round;
  };
  const readStatus = async () => JSON.parse(await invoke('evaluate', { script: statusScript }));
  const presentation = () => ({
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  });
  const prior = await readStatus();
  assert.equal(prior.state, 'rate_limited');
  result.retainedRestriction = prior.state;
  const before = world.profileRequests;
  const round = freshRound('healthy');
  let acknowledged = false;
  const navigating = invoke('navigate', { url: profile }, 5).then((value) => {
    acknowledged = true;
    return value;
  });
  await deadline(round.requested.promise, 2000, 'held profile request');
  await new Promise((resolve) => setTimeout(resolve, 75));
  assert.equal(acknowledged, false);
  assert.equal(world.contents.getURL(), post);
  await assert.rejects(invoke('evaluate', { script: statusScript }), { code: 'busy' });
  result.profileHeld = { acknowledged, retainedRoute: world.contents.getURL() === post };
  round.headers.resolve();
  assert.equal(await deadline(navigating, 3000, 'fresh profile commit'), 'started');
  await deadline(round.resourceRequested.promise, 2000, 'held profile subresource');
  const fresh = await readStatus();
  result.profileFresh = {
    state: fresh.state,
    loading: fresh.ready === 'loading',
    routeMatches: fresh.origin + fresh.path === profile,
    nativeLoading: world.contents.isLoadingMainFrame(),
    requests: world.profileRequests - before,
  };
  assert.deepEqual(result.profileFresh, {
    state: 'ok',
    loading: true,
    routeMatches: true,
    nativeLoading: true,
    requests: 1,
  });
  round.resources.resolve();
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'profile subresource completion');
  result.profileRedirects = [];
  for (const kind of ['rate_limited', 'login', 'challenge']) {
    const response = freshRound(kind);
    const navigation = invoke('navigate', { url: profile }, 5);
    await deadline(response.requested.promise, 2000, 'fresh restricted profile request');
    response.headers.resolve();
    assert.equal(
      await deadline(navigation, 3000, 'fresh restricted document commit'),
      'started',
    );
    await until(() => !world.contents.isLoadingMainFrame(), 2000, 'restricted document completion');
    const observed = await readStatus();
    assert.equal(observed.state, kind);
    result.profileRedirects.push({ expected: kind, state: observed.state });
  }
  result.profileFailures = [];
  for (const kind of ['timeout', 'cancelled', 'stale_context']) {
    const response = freshRound('empty');
    const signal = new AbortController();
    const navigation = invoke(
      'navigate',
      { url: profile },
      0.35,
      world.generation,
      signal.signal,
    ).then(
      (value) => ({ accepted: true, value }),
      (error) => ({ accepted: false, code: error.code }),
    );
    await deadline(response.requested.promise, 2000, 'uncommitted refusal request');
    // Cancelled so early, a page of Windows may have no program that tells its end.
    if (kind === 'cancelled') {
      result.neverBegan = world.contents.getOSProcessId() === 0 ? 1 : 0;
      signal.abort();
    }
    if (kind === 'stale_context') {
      browser.invocation++;
      response.headers.resolve();
    }
    const outcome = await deadline(navigation, 4000, 'uncommitted refusal');
    assert.equal(outcome.accepted, false);
    assert.equal(outcome.code, kind === 'cancelled' ? 'cancelled' : 'timeout');
    result.profileFailures.push({ kind, code: outcome.code });
    response.headers.resolve();
    if (kind !== 'stale_context') {
      const previous = world.generation++;
      assert.equal(await invoke('replace', { previous_generation: previous }), 'replaced');
      world.contents = browser.contents;
      world.contents.on('render-process-gone', () => world.rendererGone++);
    }
  }
  result.profilePresentation = presentation();
  assert.equal(world.postRequests, 1);
  result.profileCommitRequests = world.profileRequests;
  assert.equal(await invoke('close', {}), 'closed');
}

export async function hiddenView(world) {
  const {
    result, committed, finished, browser, hiddenViewDocument, hiddenViewContents, hiddenViewObject,
    sizeOf, hiddenViewBounds, window, BrowserWindow, invoke, statusScript, room,
  } = world;
  result.stage = 'hidden-native-view-fresh-profile';
  await deadline(Promise.all([committed.promise,finished.promise]),5000,'hidden native view fresh profile commit');
  assert.equal(world.initialNavigationAcknowledged,true);
  assert(browser.document > hiddenViewDocument);
  assert.equal(browser.response?.status,200);
  assert.equal(browser.contents,hiddenViewContents);
  assert.equal(browser.place,hiddenViewObject);
  assert(!browser.place.contents.isDestroyed());
  assert.equal(browser.drawn.viewport.visible,false);
  assert.deepEqual(sizeOf(browser.place),hiddenViewBounds);
  const presentation=()=>({minimized:window.isMinimized(),focused:window.isFocused(),anyFocusedWindow:BrowserWindow.getFocusedWindow()!==null,focusEvents: world.focusEvents});
  result.hiddenViewPresentation=[presentation()];
  result.hiddenViewReadiness=[];
  for(let index=0;index<2;index++) {
    const status=JSON.parse(await invoke('evaluate',{script:statusScript}));
    result.hiddenViewReadiness.push({route_matches:status.origin+status.path===profile,document_loading:status.ready==='loading',has_main:status.hasMain});
  }
  assert(result.hiddenViewReadiness.every(status=>status.route_matches&&!status.document_loading&&status.has_main));
  const committedDocument=browser.document;
  result.stage='route-presentation-shows-retained-native-view';
  const accepted=browser.setViewport({x:0,y:0,width:1000,height:Math.min(720,room().height),visible:true});
  result.shownView={accepted,visible:browser.drawn.viewport.visible,bounds:sizeOf(browser.place),expected:hiddenViewBounds,content:window.getContentBounds()};
  assert.equal(accepted,true);
  assert.equal(browser.drawn.viewport.visible,true);
  assert.deepEqual(sizeOf(browser.place),hiddenViewBounds);
  assert.equal(browser.contents,hiddenViewContents);
  assert.equal(browser.place,hiddenViewObject);
  assert(!browser.place.contents.isDestroyed());
  assert.equal(browser.document,committedDocument);
  assert.equal(browser.contents.getURL(),profile);
  assert.equal(await invoke('evaluate',{script:"document.querySelector('main')?.dataset.fixture==='hidden-ready'"}),'true');
  result.hiddenViewPresentation.push(presentation());
  for(const current of result.hiddenViewPresentation)
    assert.deepEqual(current,{minimized:true,focused:false,anyFocusedWindow:false,focusEvents:0});
  assert.equal(result.hiddenViewRestored,false);
  result.hiddenView={acknowledged:true,document_changed:true,contents_retained:true,view_retained:true,bounds_retained:true,view_shown:true,profile_requests:world.profileRequests,post_requests:world.postRequests};
  assert.equal(world.profileRequests,1);
  assert.equal(world.postRequests,0);
  assert.equal(await invoke('close',{}),'closed');
}

export async function minimized(world) {
  const { result, committed, finished, invoke, statusScript, window, BrowserWindow } = world;
  result.stage = 'first-minimized-profile';
  await deadline(
    Promise.all([committed.promise, finished.promise]),
    5000,
    'first minimized profile commit',
  );
  result.profileReadiness = [];
  for (let index = 0; index < 2; index++) {
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    result.profileReadiness.push({
      route_matches: status.origin + status.path === profile,
      document_loading: status.ready === 'loading',
      has_main: status.hasMain,
    });
  }
  assert(
    result.profileReadiness.every(
      (status) => status.route_matches && !status.document_loading && status.has_main,
    ),
  );
  result.stage = 'minimized-hydration';
  const renderingScript = `(()=>({frames:window.fixtureRendering.frames,intersections:window.fixtureRendering.intersections,hydrated:document.querySelectorAll('#posts a[href="${post}"]').length,visibility:document.visibilityState}))()`;
  await until(
    async () => {
      result.rendering = JSON.parse(await invoke('evaluate', { script: renderingScript }));
      return (
        result.rendering.frames >= 2 &&
        result.rendering.intersections >= 1 &&
        result.rendering.hydrated === 1
      );
    },
    5000,
    'genuine minimized animation and hydration',
  );
  result.afterNavigationPresentation = {
    minimized: window.isMinimized(),
    visible: window.isVisible(),
    focused: window.isFocused(),
    anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
    focusEvents: world.focusEvents,
  };
  assert.equal(result.afterNavigationPresentation.minimized, true);
  assert.equal(result.afterNavigationPresentation.focused, false);
  assert.equal(result.afterNavigationPresentation.anyFocusedWindow, false);
  assert.equal(world.focusEvents, 0);
}

export async function uncommitted(world) {
  const {
    invoke, statusScript, browser, unsent, profileRequested, result, release, initialNavigation,
    committed, finished,
  } = world;
  const observe = async () => {
    const started = performance.now();
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    const routeMatches = status.origin + status.path === profile;
    return {
      milliseconds: Math.round(performance.now() - started),
      route_matches: routeMatches,
      document_loading: status.ready === 'loading',
      has_main: status.hasMain,
      has_article: status.hasArticle,
      admitted: routeMatches && status.ready !== 'loading' && status.hasMain,
      native_loading: browser.contents.isLoadingMainFrame(),
      contents_url_empty: unsent(browser.contents),
      profile_response_held: !world.released,
    };
  };
  await deadline(profileRequested.promise, 5000, 'profile request callback');
  result.profileRequestObserved = true;
  result.stage = 'held-status';
  await new Promise((resolve) => setTimeout(resolve, 75));
  assert.equal(world.initialNavigationAcknowledged, false);
  await assert.rejects(invoke('evaluate', { script: statusScript }), { code: 'busy' });
  assert.equal(world.released, false);
  assert.equal(
    result.navigationEvents.some((event) => event.event === 'commit'),
    false,
  );
  result.uncommittedAcknowledged = world.initialNavigationAcknowledged;
  result.uncommittedReadRefused = true;
  result.stage = 'release-profile';
  release();
  assert.equal(await deadline(initialNavigation, 5000, 'profile acknowledgment'), 'started');
  await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'profile commit');
  result.stage = 'committed-status';
  result.afterCommit = [await observe(), await observe()];
  for (const status of result.afterCommit) {
    assert.equal(status.route_matches, true);
    assert.equal(status.document_loading, false);
    assert.equal(status.has_main, true);
    assert.equal(status.admitted, true);
  }
}

export async function committed(world) {
  const { committed, requested, browser, window, patches, result, invoke } = world;
  await deadline(Promise.all([committed.promise, requested.promise]), 5000, 'fixture commit');
  assert.equal(browser.contents.getURL(), profile);
  assert.equal(browser.contents.isLoadingMainFrame(), true);
  assert.equal(world.released, false);
  assert.equal(window.isVisible(), false);
  assert.equal(window.isFocused(), false);
  assert.equal(
    patches.some((patch) => patch.loading === true),
    true,
  );

  // Public main-frame execution reads the exact committed, parser-blocked document.
  const frameStarted = performance.now();
  result.stage = 'frame-read';
  const readFrame = async () => {
    const read = await browser.contents.mainFrame.executeJavaScript(script, false);
    // Committed, but a slow computer has not parsed the first part yet.
    return read?.marker === expectedFacts.marker ? read : (await new Promise((next) => setTimeout(next, 20)), readFrame());
  };
  const frame = await deadline(readFrame(), 750, 'main frame execution');
  result.frameMilliseconds = Math.round(performance.now() - frameStarted);
  assert.deepEqual(frame, expectedFacts);
  assert.equal(browser.contents.isLoadingMainFrame(), true);
  assert.equal(world.released, false);

  const started = performance.now();
  result.stage = 'adapter-read';
  try {
    result.adapter = JSON.parse(await invoke('evaluate', { script }));
    result.adapterOutcome = 'ready';
  } catch (error) {
    // Keep only the adapter's closed fault code, never an exception chain.
    assert(['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code));
    result.adapterOutcome = error.code;
  }
  result.adapterMilliseconds = Math.round(performance.now() - started);
  result.frame = frame;
  result.resourceHeldThroughEvaluation = !world.released;
}

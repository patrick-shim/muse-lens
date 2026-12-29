// Posts that are opened by their address, and pages that are loaded again.
import assert from 'node:assert/strict';
import {
  challengeRoute, deadline, deferred, engineScript, loginRoute, nextPost, post, profile, queriedPost,
  until,
} from './fixtures.mjs';

export async function directWorklist(world) {
  const { result, invoke, sizeOf, browser, window, statusScript } = world;
  result.stage = 'direct-prior-post';
  const ownershipDocument = (url, entry = 'direct', selected = 'loading_fixture') => ({
    url,
    entry,
    profile: selected,
  });
  const ownershipUnavailable = 'ownership_document_unavailable';
  const readOwnership = (binding, script = "'closed_fixture_result'", signal) =>
    invoke('evaluate', { script, ownership_document: binding }, 0.75, world.generation, signal);
  await until(
    () => world.contents.getURL() === post && !world.contents.isLoadingMainFrame(),
    3000,
    'direct prior post commit',
  );
  const originalContents = world.contents;
  const originalBounds = sizeOf(browser.place);
  const carouselState = `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search,y:scrollY,width:innerWidth,height:innerHeight}))()`;
  const observe = async () => JSON.parse(await invoke('evaluate', { script: carouselState }));
  const advance = () =>
    invoke('evaluate', {
      script: "document.querySelector('button').click();'clicked'",
    });
  assert.equal(await advance(), 'clicked');
  result.directPrior = await observe();
  assert.equal(result.directPrior.query, '?img_index=2');
  assert.deepEqual(result.directPrior.activeSlides, [2]);
  result.stage = 'direct-minimized-resize';
  window.setSize(1100, 780);
  browser.layout();
  assert.deepEqual(sizeOf(browser.place), originalBounds);
  assert(originalBounds.width > 0 && originalBounds.height > 0);

  result.directEntryRequests = [];
  const navigateNext = async () => {
    const before = world.postRequests;
    assert.equal(await invoke('navigate', { url: nextPost }), 'started');
    assert.equal(world.contents.getURL(), nextPost);
    await until(() => !world.contents.isLoadingMainFrame(), 2000, 'direct post fixture settled');
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    assert.equal(status.origin + status.path, nextPost);
    assert.notEqual(status.ready, 'loading');
    assert.equal(status.hasArticle, true);
    result.directEntryRequests.push(world.postRequests - before);
    assert.equal(world.postRequests - before, 1);
    return observe();
  };
  result.stage = 'direct-next-post';
  result.directNext = await navigateNext();
  result.stage = 'ownership-document-direct';
  assert.equal(await readOwnership(ownershipDocument(nextPost)), 'closed_fixture_result');
  assert.equal(
    await readOwnership(ownershipDocument(nextPost, 'direct', 'foreign_fixture'),
      "window.refusedOwnershipRead=true;'unexpected'"),
    ownershipUnavailable,
  );
  assert.equal(await invoke('evaluate', { script: 'window.refusedOwnershipRead===true' }), 'false');
  for (const binding of [
    ownershipDocument(`${nextPost}?img_index=2`),
    ownershipDocument(nextPost, 'other'),
    { ...ownershipDocument(nextPost), diagnostic: true },
  ]) assert.throws(() => readOwnership(binding), { code: 'protocol' });
  const ownershipAbort = new AbortController();
  ownershipAbort.abort();
  await assert.rejects(readOwnership(ownershipDocument(nextPost), "'unexpected'", ownershipAbort.signal), {
    code: 'cancelled',
  });
  assert.equal(await readOwnership(ownershipDocument(nextPost), `new Promise(resolve=>{
        history.pushState({},'',${JSON.stringify(post)});
        history.pushState({},'',${JSON.stringify(nextPost)});
        setTimeout(()=>resolve('unexpected'),100);
      })`), ownershipUnavailable, 'same-document departure and return invalidate the current read');
  assert.equal(result.directNext.query, '');
  assert.deepEqual(result.directNext.activeSlides, [1]);
  assert(result.directNext.document > result.directPrior.document);
  assert.equal(await advance(), 'clicked');
  const retained = await observe();
  assert.equal(retained.query, '');
  assert.deepEqual(retained.activeSlides, [2]);
  result.stage = 'direct-retained-carousel-reset';
  result.directReset = await navigateNext();
  assert(result.directReset.document > retained.document);
  assert.equal(result.directReset.query, '');
  assert.deepEqual(result.directReset.activeSlides, [1]);

  result.stage = 'direct-fresh-ack-waits-for-commit';
  world.directHold = { requested: deferred(), resume: deferred(), taken: false };
  let delayedSettled = false;
  const beforeDelayed = world.postRequests;
  const delayed = invoke('navigate', { url: nextPost }, 3).finally(() => {
    delayedSettled = true;
  });
  await deadline(world.directHold.requested.promise, 1000, 'held direct response requested');
  world.contents.emit('did-finish-load');
  await new Promise((resolve) => setTimeout(resolve, 25));
  assert.equal(
    delayedSettled,
    false,
    'old-document finish cannot acknowledge fresh navigation',
  );
  await assert.rejects(readOwnership(ownershipDocument(nextPost)), { code: 'busy' });
  world.directHold.resume.resolve();
  assert.equal(await delayed, 'started');
  world.directHold = null;
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'delayed direct fixture settled');
  const afterDelayed = await observe();
  assert(afterDelayed.document > result.directReset.document);
  assert.deepEqual(afterDelayed.activeSlides, [1]);
  assert.equal(world.postRequests - beforeDelayed, 1);
  result.directDelayedOldFinishRefused = true;

  result.stage = 'direct-fresh-commit-before-subresource';
  world.directResource = { requested: deferred(), resume: deferred() };
  const beforeHeldResource = world.postRequests;
  const navigationWithResource = invoke('navigate', { url: nextPost }, 3);
  await deadline(world.directResource.requested.promise, 1500, 'post subresource request');
  assert.equal(
    await deadline(navigationWithResource, 1500, 'post ACK before subresource release'),
    'started',
  );
  await until(
    async () => {
      const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
      return status.ready === 'interactive' &&
        status.origin + status.path === nextPost && status.hasArticle;
    },
    1500,
    'interactive post with pending subresource',
  );
  assert.equal(world.contents.isLoadingMainFrame(), true);
  assert.equal(await readOwnership(ownershipDocument(nextPost)), 'closed_fixture_result');
  assert.equal(await invoke('evaluate', {
    script: 'window.ownershipFixtureResourceLoaded===true',
  }), 'false');
  assert.equal(world.postRequests - beforeHeldResource, 1);
  world.directResource.resume.resolve();
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'post subresource completion');
  world.directResource = null;
  const afterHeldResource = await observe();
  assert(afterHeldResource.document > afterDelayed.document);
  assert.deepEqual(afterHeldResource.activeSlides, [1]);
  result.directInteractiveOwnership = true;

  result.stage = 'direct-stale-generation-refusal';
  const beforeRefusal = world.postRequests;
  await assert.rejects(invoke('navigate', { url: nextPost }, 0.75, world.generation + 1), {
    code: 'stale_session',
  });
  assert.equal(world.postRequests, beforeRefusal);
  assert.deepEqual(await observe(), afterHeldResource);
  result.directStaleRefused = true;

  result.stage = 'direct-wrong-final-route';
  world.redirectDirectPost = true;
  await assert.rejects(invoke('navigate', { url: nextPost }), { code: 'post_route_refused' });
  assert.equal(world.contents.getURL(), post);
  assert.equal(browser.quarantined, false);
  const wrongStatus = JSON.parse(await invoke('evaluate', { script: statusScript }));
  result.directWrongRouteMatches = wrongStatus.origin + wrongStatus.path === nextPost;
  assert.equal(result.directWrongRouteMatches, false);
  result.directProfileRequests = world.profileRequests;
  result.directSameContents =
    world.contents === originalContents && browser.contents === originalContents;
  result.directGeneration = world.generation;
  result.directBounds = sizeOf(browser.place);
  result.directPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.equal(world.profileRequests, 0);
  assert(result.navigationEvents.every((event) => !event.requestedProfile));
  assert.equal(result.directSameContents, true);
  assert.equal(world.generation, 1);
  assert.deepEqual(result.directBounds, originalBounds);
  for (const facts of [result.directPrior, result.directNext, result.directReset]) {
    assert.equal(facts.y, 0);
    assert.equal(facts.width, originalBounds.width);
    assert.equal(facts.height, originalBounds.height);
  }
  assert.deepEqual(result.directPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });

  result.stage = 'direct-redirect-status-classification';
  world.redirectDirectPost = false;
  result.directRedirectStates = [];
  for (const [route, state] of [
    [loginRoute, 'login'],
    [challengeRoute, 'challenge'],
  ]) {
    world.redirectDirectRoute = route;
    await assert.rejects(invoke('navigate', { url: nextPost }), { code: 'post_route_refused' });
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    assert.equal(world.contents.getURL(), route);
    assert.equal(status.state, state);
    assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
    assert.equal(browser.quarantined, false);
    result.directRedirectStates.push(state);
  }
  world.redirectDirectRoute = null;
  result.stage = 'direct-completed-rate-limit';
  world.directResponse429 = true;
  const beforeRateLimit = world.postRequests;
  assert.equal(await invoke('navigate', { url: nextPost }), 'started');
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'HTTP429 fixture settled');
  const limited = JSON.parse(await invoke('evaluate', { script: statusScript }));
  assert.equal(limited.state, 'rate_limited');
  assert.equal(limited.reason, 'rate_limit_response');
  assert.equal(world.postRequests - beforeRateLimit, 1);
  result.directRateLimit = limited.state;
  assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
  world.directResponse429 = false;

  result.stage = 'ownership-document-profile-grid';
  world.ownershipGridStatus = 403;
  assert.equal(await invoke('navigate', { url: profile }), 'started');
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'ownership profile failure settled');
  assert.equal(await invoke('evaluate', { script: "document.querySelector('main')!==null" }), 'true');
  assert.equal(await readOwnership(ownershipDocument(profile, 'profile_grid')), ownershipUnavailable);
  assert.throws(() => readOwnership(ownershipDocument(nextPost, 'profile_grid')), { code: 'protocol' });
  assert.throws(() => readOwnership(ownershipDocument(profile, 'profile_grid', 'foreign_fixture')), { code: 'protocol' });
  world.ownershipGridStatus = 200;

  result.stage = 'ownership-document-profile-link';
  assert.equal(await invoke('navigate', { url: profile }), 'started');
  await until(() => !world.contents.isLoadingMainFrame(), 2000, 'ownership profile ready');
  assert.equal(await readOwnership(ownershipDocument(profile, 'profile_grid')), 'closed_fixture_result');
  const beforeProfileLink = world.postRequests;
  assert.equal(await invoke('evaluate', {
    script: `history.pushState({},'',${JSON.stringify(nextPost)});'moved'`,
  }), 'moved');
  assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
  assert.equal(await readOwnership(ownershipDocument(nextPost, 'profile_link')), 'closed_fixture_result');
  assert.equal(world.postRequests, beforeProfileLink);
  assert.equal(world.profileRequests, 2);
  result.ownershipDocument = true;

  result.stage = 'direct-cancelled-unknown-ack';
  world.directHold = { requested: deferred(), resume: deferred(), taken: false };
  const abort = new AbortController();
  const cancelled = invoke('navigate', { url: nextPost }, 3, world.generation, abort.signal);
  await deadline(world.directHold.requested.promise, 1000, 'cancelled direct request dispatched');
  assert.throws(() => browser.beginInvocation(), { code: 'busy' });
  const beforeBusy = world.postRequests;
  await assert.rejects(invoke('navigate', { url: post }), { code: 'busy' });
  assert.equal(world.postRequests, beforeBusy);
  abort.abort();
  await assert.rejects(cancelled, { code: 'cancelled' });
  world.directHold.resume.resolve();
  world.directHold = null;
  result.directCancelledRefused = true;

  result.stage = 'direct-old-view-events-and-timeout';
  const retiredContents = world.contents;
  assert.equal(
    await invoke('replace', { previous_generation: world.generation }, 0.75, world.generation + 1),
    'replaced',
  );
  world.generation++;
  world.contents = browser.contents;
  world.contents.on('render-process-gone', () => world.rendererGone++);
  assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
  world.directHold = { requested: deferred(), resume: deferred(), taken: false };
  let timedSettled = false;
  const timed = invoke('navigate', { url: nextPost }, 0.15).finally(() => {
    timedSettled = true;
  });
  await deadline(world.directHold.requested.promise, 1000, 'timed direct request dispatched');
  retiredContents.emit('did-navigate', {}, nextPost, 200);
  retiredContents.emit('did-finish-load');
  await new Promise((resolve) => setTimeout(resolve, 25));
  assert.equal(timedSettled, false, 'retired-view events cannot acknowledge current request');
  await assert.rejects(timed, { code: 'timeout' });
  world.directHold.resume.resolve();
  world.directHold = null;
  result.directOldViewEventsRefused = true;
  result.directTimeoutRefused = true;
}

export async function replacementDirect(world) {
  const { result, invoke, browser, unsent, sizeOf, statusScript, window } = world;
  result.stage = 'replacement-direct-initial-target';
  await until(
    () => world.contents.getURL() === nextPost && !world.contents.isLoadingMainFrame(),
    3000,
    'initial exact target commit',
  );
  const oldContents = world.contents;
  result.stage = 'replacement-direct-read-timeout';
  await assert.rejects(invoke('evaluate', { script: 'new Promise(()=>{})' }, 0.1), {
    code: 'timeout',
  });
  assert.equal(browser.quarantined, false);
  assert.equal(world.rendererGone, 1);
  result.stage = 'replacement-direct-guarded-replace';
  assert.equal(await invoke('replace', { previous_generation: 1 }, 0.75, 2), 'replaced');
  world.generation = 2;
  world.contents = browser.contents;
  await browser.place.preparing;
  world.contents.on('render-process-gone', () => world.rendererGone++);
  result.replacementInitiallyUnloaded = unsent(world.contents);
  assert.equal(result.replacementInitiallyUnloaded, true);
  result.replacementDirectBounds = sizeOf(browser.place);
  assert(result.replacementDirectBounds.width > 0 && result.replacementDirectBounds.height > 0);
  const afterReplacement = result.recoveryCommands.length;

  // A new view has no loaded document. Its first engine request must load
  // the same exact target; evaluating status here can never establish readiness.
  result.stage = 'replacement-direct-first-load';
  let targetCommitted = false;
  world.contents.once('did-navigate', (_event, url) => {
    if (url === nextPost) targetCommitted = true;
  });
  result.replacementDirectReadiness = { firstLoad: [] };
  const ready = async (phase) => {
    const expires = performance.now() + 3000;
    let stable = 0;
    while (stable < 2) {
      const remaining = (expires - performance.now()) / 1000;
      assert(remaining >= 0.1, 'replacement readiness absolute deadline expired');
      if (phase === 'firstLoad' && result.replacementDirectReadiness.firstLoad.length === 0) {
        result.replacementFirstRead = {
          beforeCommit: !targetCommitted,
        };
      }
      const status = JSON.parse(
        await invoke('evaluate', { script: statusScript }, Math.min(0.75, remaining)),
      );
      const sample = {
        routeMatches: status.origin + status.path === nextPost,
        loading: status.ready === 'loading',
        hasMain: status.hasMain,
        hasArticle: status.hasArticle,
      };
      result.replacementDirectReadiness[phase].push(sample);
      stable =
        sample.routeMatches && !sample.loading && (sample.hasMain || sample.hasArticle)
          ? stable + 1
          : 0;
      if (stable < 2) await new Promise((resolve) => setTimeout(resolve, 25));
    }
  };
  world.delayDirectTarget = true;
  assert.equal(await invoke('navigate', { url: nextPost }), 'started');
  // Canonical-post ACK now binds the fresh document; the first status read
  // therefore follows its commit, without a second canonical request.
  await ready('firstLoad');
  assert.equal(result.replacementFirstRead.beforeCommit, false);
  assert.equal(result.replacementDelayedTargetResponses, 1);
  result.replacementDirectState = JSON.parse(
    await invoke('evaluate', {
      script: `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search,fixtureOwnerMatches:document.querySelector('article>header>a')?.href===${JSON.stringify(profile)},canonicalMatches:document.querySelector('link[rel="canonical"]')?.href===${JSON.stringify(nextPost)},width:innerWidth,height:innerHeight,y:scrollY}))()`,
    }),
  );
  result.replacementDirectCommands = result.recoveryCommands.slice(afterReplacement);
  const commands = result.replacementDirectCommands;
  assert.equal(commands[0].op, 'navigate');
  assert(commands.slice(1).every((command) => command.op === 'evaluate'));
  assert.equal(commands.filter((command) => command.op === 'navigate').length, 1);
  assert.equal(commands.filter((command) => command.op === 'reload').length, 0);
  assert(commands.every((command) => command.generation === 2));
  const state = result.replacementDirectState;
  assert.equal(state.document, 2);
  assert.deepEqual(state.activeSlides, [1]);
  assert.equal(state.query, '');
  assert.equal(state.fixtureOwnerMatches, true);
  assert.equal(state.canonicalMatches, true);
  assert.equal(state.width, result.replacementDirectBounds.width);
  assert.equal(state.height, result.replacementDirectBounds.height);
  assert.equal(state.y, 0);
  assert.equal(world.profileRequests, 0);
  result.replacementDirectProfileRequests = world.profileRequests;
  await until(() => oldContents.isDestroyed(), 1000, 'old target contents destruction');
  result.replacementOldContentsDestroyed = oldContents.isDestroyed();
  result.replacementDirectPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.replacementDirectPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}

export async function settlement(world) {
  const { result, committed, finished, invoke, browser, sizeOf, statusScript, window } = world;
  result.stage = 'settlement-first-profile';
  await deadline(
    Promise.all([committed.promise, finished.promise]),
    5000,
    'settlement profile commit',
  );
  const oldContents = world.contents;
  result.stage = 'settlement-timed-out-read';
  try {
    await invoke('evaluate', { script: 'new Promise(()=>{})' }, 0.1);
    assert.fail('the deliberately unacknowledged read must time out');
  } catch (error) {
    result.readFault = error.code;
    assert.equal(error.code, 'timeout');
  }
  result.settledQuarantine = browser.quarantined;
  assert.equal(
    result.settledQuarantine,
    false,
    'renderer termination must settle the original quarantine',
  );
  result.rendererGoneBeforeDeadRead = world.rendererGone;
  assert.equal(world.rendererGone, 1);
  result.stage = 'settlement-dead-frame-refusal';
  try {
    await invoke('evaluate', { script: "'must_not_execute'" }, 0.5);
    assert.fail('the terminated frame must refuse execution');
  } catch (error) {
    result.deadReadFault = error.code;
    assert.equal(error.code, 'navigation_failed');
  }
  assert.equal(world.rendererGone, 1, 'a known dead frame must not trigger another renderer crash');
  assert.equal(browser.quarantined, false);
  result.stage = 'settlement-guarded-replace';
  assert.equal(await invoke('replace', { previous_generation: 1 }, 0.75, 2), 'replaced');
  world.generation = 2;
  world.contents = browser.contents;
  await browser.place.preparing;
  world.contents.on('render-process-gone', () => world.rendererGone++);
  result.replacementViewBounds = sizeOf(browser.place);
  result.oldContentsDestroyedImmediately = oldContents.isDestroyed();
  await until(() => oldContents.isDestroyed(), 1000, 'terminated old contents destruction');
  result.oldContentsDestroyed = oldContents.isDestroyed();
  assert.equal(result.oldContentsDestroyed, true);
  const profileCommitted = deferred(),
    profileFinished = deferred();
  world.contents.once('did-navigate', (_event, url) => {
    if (url === profile) profileCommitted.resolve();
  });
  world.contents.once('did-finish-load', () => profileFinished.resolve());
  assert.equal(await invoke('navigate', { url: profile }), 'started');
  await deadline(
    Promise.all([profileCommitted.promise, profileFinished.promise]),
    5000,
    'replacement profile commit',
  );
  result.stage = 'settlement-fresh-profile-readiness';
  result.replacementViewport = JSON.parse(
    await invoke('evaluate', {
      script: 'JSON.stringify({width:innerWidth,height:innerHeight})',
    }),
  );
  result.replacementReadiness = [];
  for (let index = 0; index < 2; index++) {
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    result.replacementReadiness.push({
      exactProfile: status.origin + status.path === profile,
      ready: status.ready !== 'loading',
      hasMain: status.hasMain,
    });
  }
  assert(
    result.replacementReadiness.every(
      (facts) => facts.exactProfile && facts.ready && facts.hasMain,
    ),
  );
  const [template, routeGuard, membership] = await Promise.all([
    engineScript('profile_post_anchor_script_template'),
    engineScript('profile_route_guard_helper'),
    engineScript('profile_post_membership_helper'),
  ]);
  const anchorScript = (click) =>
    template
      .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
      .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'))
      .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard)
      .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', membership)
      .replaceAll('__SHOULD_CLICK__', String(click));
  result.stage = 'settlement-fresh-owned-anchor';
  assert.equal(await invoke('evaluate', { script: anchorScript(false) }), 'found');
  result.anchorAcknowledgement = await invoke('evaluate', { script: anchorScript(true) });
  assert.equal(result.anchorAcknowledgement, 'clicked');
  await until(
    () => world.contents.getURL() === post && !world.contents.isLoadingMainFrame(),
    3000,
    'replacement owned anchor navigation',
  );
  const final = JSON.parse(await invoke('evaluate', { script: statusScript }));
  result.replacementPost = {
    exactPost: final.origin + final.path === post,
    ready: final.ready !== 'loading',
    hasArticle: final.hasArticle,
  };
  assert.deepEqual(result.replacementPost, { exactPost: true, ready: true, hasArticle: true });
  result.settlementPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.settlementPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}

export async function carouselReload(world) {
  const { result, invoke, window, statusScript } = world;
  const carouselState = `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search}))()`;
  result.beforeReload = JSON.parse(await invoke('evaluate', { script: carouselState }));
  assert.deepEqual(result.beforeReload, {
    document: 1,
    activeSlides: [2],
    query: '?img_index=2',
  });
  assert.equal(world.contents.getURL(), queriedPost);
  const canonicalCommitted = deferred(),
    canonicalFinished = deferred();
  world.contents.once('did-navigate', (_event, url) => {
    if (url === post) canonicalCommitted.resolve();
  });
  world.contents.once('did-finish-load', () => canonicalFinished.resolve());
  result.stage = 'canonical-carousel-reload';
  try {
    result.reloadAcknowledgement = await invoke('reload', { url: post }, 3);
  } catch (error) {
    result.postRequests = world.postRequests;
    result.rendererGone = world.rendererGone;
    result.reloadFault = error.code;
    result.reloadPresentation = {
      minimized: window.isMinimized(),
      focused: window.isFocused(),
      focusEvents: world.focusEvents,
    };
    throw error;
  }
  assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
  await deadline(
    Promise.all([canonicalCommitted.promise, canonicalFinished.promise]),
    5000,
    'canonical carousel commit',
  );
  result.stage = 'canonical-carousel-readiness';
  result.afterReloadReadiness = [];
  for (let index = 0; index < 2; index++) {
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    result.afterReloadReadiness.push({
      route_matches: status.origin + status.path === post,
      document_loading: status.ready === 'loading',
      has_main: status.hasMain,
      has_article: status.hasArticle,
    });
  }
  result.afterReload = JSON.parse(await invoke('evaluate', { script: carouselState }));
  result.postRequests = world.postRequests;
  result.reloadPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.afterReload, { document: 2, activeSlides: [1], query: '' });
  assert.equal(world.contents.getURL(), post);
  assert(
    result.afterReloadReadiness.every(
      (status) =>
        status.route_matches &&
        !status.document_loading &&
        status.has_main &&
        status.has_article,
    ),
  );
  assert.equal(world.postRequests, 2);
  assert.equal(window.isMinimized(), true);
  assert.equal(window.isFocused(), false);
  assert.equal(world.focusEvents, 0);
}

// A post that is opened from the list, and what every case does before it looks at one.
import assert from 'node:assert/strict';
import {
  deadline, deferred, engineScript, post, profile, queriedPost, summaryCase, until,
} from './fixtures.mjs';

/** Clicks the post on the list, and waits for it. */
export async function openPost(world) {
  const {
    committed, finished, caseName, browser, result, invoke, sizeOf, room, window, statusScript,
  } = world;
  await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'profile commit');
  const [template, routeGuard, membership] = await Promise.all([
    engineScript('profile_post_anchor_script_template'),
    engineScript('profile_route_guard_helper'),
    engineScript('profile_post_membership_helper'),
  ]);
  // Assemble the exact Rust scripts::anchor template with its maintained
  // ownership/membership helpers; preserve native DOM click and hit testing.
  const anchorScript = (click) =>
    template
      .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
      .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'))
      .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard)
      .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', membership)
      .replaceAll('__SHOULD_CLICK__', String(click));
  if (caseName === 'split-next')
    browser.setViewport({ x: 0, y: 0, width: 1000, height: 234, visible: true });
  if (caseName === 'shared-canonical')
    browser.setViewport({ x: 0, y: 0, width: 1000, height: 354, visible: true });
  result.stage = 'anchor-read';
  result.anchorRead = await invoke('evaluate', { script: anchorScript(false) });
  assert.equal(result.anchorRead, 'found');
  if (caseName === summaryCase) {
    result.stage = 'summary-collaborators-minimized-viewport';
    const retainedView = browser.place;
    const retainedBounds = sizeOf(retainedView);
    const nativeWidth = room().width;
    const profileFrame = world.contents.mainFrame;
    const viewportScript = 'JSON.stringify({width:innerWidth,height:innerHeight})';
    const viewport = JSON.parse(await invoke('evaluate', { script: viewportScript }));
    assert.deepEqual(viewport, { width: retainedBounds.width, height: retainedBounds.height });
    // The screen of a test computer may have made the window smaller already.
    // Windows keeps the size of a minimized window.
    if (process.platform !== 'win32') {
      window.setSize(Math.min(1100, nativeWidth - 100), 600);
      await until(() => room().width < nativeWidth, 1500, 'minimized resize');
    }
    assert.deepEqual(sizeOf(browser.place), retainedBounds, 'a resize alone moves nothing while minimized');
    assert.equal(browser.setViewport({ x: 0, y: 0, width: 900, height: 354, visible: true }), true);
    assert.equal(browser.place, retainedView);
    assert.equal(world.contents.mainFrame, profileFrame);
    assert.equal(world.contents.getURL(), profile);
    // A freshly reported slot applies even while minimized.
    const resized = { width: 900, height: 354 };
    assert.deepEqual(sizeOf(browser.place), { ...resized });
    await until(async () => JSON.parse(await invoke('evaluate', { script: viewportScript })).width === resized.width, 1500, 'minimized slot');
    assert.deepEqual(JSON.parse(await invoke('evaluate', { script: viewportScript })), resized);
    assert(window.isMinimized() && !window.isFocused() && world.focusEvents === 0);
    result.summaryEntryViewport = resized;
  }
  const postCommitted = deferred(),
    postFinished = deferred();
  const clickedDestination = caseName === 'carousel-reload' ? queriedPost : post;
  world.contents.once('did-navigate', (_event, url) => {
    if (url === clickedDestination) postCommitted.resolve();
  });
  world.contents.once('did-finish-load', () => postFinished.resolve());
  const previousFrame = world.contents.mainFrame;
  result.stage = 'anchor-click';
  const started = performance.now();
  try {
    result.anchorAcknowledgement = await invoke('evaluate', { script: anchorScript(true) });
  } catch (error) {
    assert(['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code));
    result.anchorAcknowledgementFault = error.code;
  }
  result.anchorMilliseconds = Math.round(performance.now() - started);
  result.previousFrameDestroyedAfterAcknowledgement = previousFrame.isDestroyed();
  result.sameMainFrameAfterAcknowledgement = previousFrame === world.contents.mainFrame;
  result.stage = 'post-commit';
  await deadline(
    Promise.all([postCommitted.promise, postFinished.promise]),
    5000,
    'post commit',
  );
  result.stage = 'post-status';
  result.postReadiness = [];
  for (let index = 0; index < 2; index++) {
    const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
    result.postReadiness.push({
      route_matches: status.origin + status.path === post,
      document_loading: status.ready === 'loading',
      has_main: status.hasMain,
      has_article: status.hasArticle,
    });
  }
  result.postRequests = world.postRequests;
  result.previousFrameDestroyedAfterCommit = previousFrame.isDestroyed();
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.equal(result.anchorAcknowledgementFault, undefined);
  assert.equal(world.postRequests, 1);
  assert(
    result.postReadiness.every(
      (status) =>
        status.route_matches &&
        !status.document_loading &&
        status.has_main &&
        (['split-next', 'shared-canonical'].includes(caseName) || status.has_article),
    ),
  );
}

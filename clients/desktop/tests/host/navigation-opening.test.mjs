// How the first page opens.
import assert from 'node:assert/strict';
import { coldInitializationCases, expectedFacts, hiddenViewMinimizedCase } from './navigation/fixtures.mjs';
import { runCase, test } from './navigation/run.mjs';

function committed({ result }) {
  assert.equal(result.resourceHeldThroughEvaluation, true);
  assert.deepEqual(result.frame, expectedFacts);
  assert.equal(result.adapterOutcome, 'ready');
  assert.deepEqual(result.adapter, expectedFacts);
  assert(result.adapterMilliseconds < 750);
}
function uncommitted({ result }) {
  assert.equal(result.initialURLEmpty, true);
  assert.equal(result.profileRequestObserved, true);
  assert.equal(result.uncommittedAcknowledged, false);
  assert.equal(result.uncommittedReadRefused, true);
  assert.equal(result.afterCommit.length, 2);
  assert(
    result.afterCommit.every((status) => status.admitted && !status.profile_response_held),
  );
  assert.equal(result.navigationEvents.filter((event) => event.event === 'start').length, 1);
  assert.equal(result.navigationEvents.filter((event) => event.event === 'commit').length, 1);
  assert.equal(
    result.navigationEvents.some((event) => event.event === 'fail'),
    false,
  );
}
function profileCommit({ result }) {
  assert.equal(result.retainedRestriction, 'rate_limited');
  assert.deepEqual(result.profileHeld, { acknowledged: false, retainedRoute: true });
  assert.deepEqual(result.profileFresh, {
    state: 'ok',
    loading: true,
    routeMatches: true,
    nativeLoading: true,
    requests: 1,
  });
  assert.deepEqual(result.profileRedirects, [
    { expected: 'rate_limited', state: 'rate_limited' },
    { expected: 'login', state: 'login' },
    { expected: 'challenge', state: 'challenge' },
  ]);
  assert.deepEqual(result.profileFailures, [
    { kind: 'timeout', code: 'timeout' },
    { kind: 'cancelled', code: 'cancelled' },
    { kind: 'stale_context', code: 'timeout' },
  ]);
  assert.equal(result.profileCommitRequests, 7);
  assert.equal(result.profileCommands.filter((op) => op === 'navigate').length, 8);
  assert.equal(result.profileCommands.filter((op) => op === 'reload').length, 0);
  assert.deepEqual(result.profilePresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.equal(result.deniedRequests, 0);
}
function minimized({ result }) {
  for (const presentation of [
    result.beforeNavigationPresentation,
    result.afterNavigationPresentation,
  ]) {
    assert.equal(presentation.minimized, true);
    assert.equal(presentation.focused, false);
    assert.equal(presentation.anyFocusedWindow, false);
    assert.equal(presentation.focusEvents, 0);
  }
  assert.equal(result.beforeNavigationPresentation.remoteURLEmpty, true);
  assert.equal(result.profileReadiness.length, 2);
  assert(
    result.profileReadiness.every(
      (status) => status.route_matches && !status.document_loading && status.has_main,
    ),
  );
  assert(result.rendering.frames >= 2);
  assert(result.rendering.intersections >= 1);
  assert.equal(result.rendering.hydrated, 1);
}
function cold({ loopbackRequests, result }) {
  assert.equal(loopbackRequests, 1);
  assert.equal(result.initialURLEmpty, true);
  assert.equal(result.sessionPersistent, true);
  assert.equal(result.sessionStorageOwned, true);
  assert.deepEqual(result.beforeOwnedNavigation, {
    document: 1,
    urlEmpty: true,
    profileRequests: 0,
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.equal(result.preEntryStatus.code, 'navigation_failed');
  assert.equal(result.preEntryStatus.replacements, 1);
  assert.equal(result.preEntryStatus.quarantined, false);
  assert(result.preEntryStatus.elapsedMs < 750);
  assert.deepEqual(result.beforeDirectPost, {
    generation: 2,
    document: 2,
    urlEmpty: true,
    profileRequests: 0,
    postRequests: 0,
  });
  const outcome = result.coldInitialization;
  assert.equal(outcome.acknowledged, true);
  assert.equal(outcome.document, 3);
  assert.equal(outcome.httpStatus, 200);
  assert.equal(outcome.contentsRetained, true);
  assert.equal(outcome.viewRetained, true);
  assert.equal(outcome.boundsRetained, true);
  assert.equal(outcome.nativeViewVisible, true);
  assert.equal(outcome.profileRequests, 0);
  assert.equal(outcome.postRequests, 1);
  assert.equal(outcome.network.requestObserved, true);
  assert.equal(outcome.network.responseObserved, true);
  assert.equal(outcome.minimized, true);
  assert.equal(outcome.focused, false);
  assert.equal(outcome.anyFocusedWindow, false);
  assert.equal(outcome.focusEvents, 0);
  assert.equal(outcome.restored, false);
  assert.equal(result.observerReleased, true);
  assert.deepEqual(result.coldCommands, ['begin', 'evaluate', 'replace', 'navigate', 'close']);
  assert.equal(result.deniedRequests, 0);
  assert.deepEqual(result.navigationEvents, [
    {event: 'start', requestedProfile: false},
    {event: 'commit', requestedProfile: false},
  ]);
}
function hiddenView({ result }) {
  assert.equal(result.beforeNavigationPresentation.minimized,true);
  assert.equal(result.beforeNavigationPresentation.focused,false);
  assert.equal(result.beforeNavigationPresentation.anyFocusedWindow,false);
  assert.equal(result.beforeNavigationPresentation.remoteURLEmpty,true);
  assert.deepEqual(result.hiddenView,{acknowledged:true,document_changed:true,contents_retained:true,view_retained:true,bounds_retained:true,view_shown:true,profile_requests:1,post_requests:0});
  assert.equal(result.hiddenViewRestored,false);
  assert.equal(result.hiddenViewReadiness.length,2);
  assert(result.hiddenViewReadiness.every(status=>status.route_matches&&!status.document_loading&&status.has_main));
  assert.deepEqual(result.hiddenViewPresentation,[0,1].map(()=>({minimized:true,focused:false,anyFocusedWindow:false,focusEvents:0})));
}

test(
  'committed loading profile supports a bounded managed readiness read',
  { timeout: 30_000 },
  (t) => runCase(t, 'committed', committed),
);
test(
  'uncommitted profile navigation withholds acknowledgment and readiness until commit',
  { timeout: 30_000 },
  (t) => runCase(t, 'uncommitted', uncommitted),
);
test(
  'minimized profile commit refuses retained rate-limit reads and preserves fresh restrictions and mutation fences',
  { timeout: 30_000 },
  (t) => runCase(t, 'profile-commit', profileCommit),
);
test(
  'initial production minimized lifecycle admits the first profile and genuine hydration',
  { timeout: 30_000 },
  (t) => runCase(t, 'minimized', minimized),
);
for (const name of coldInitializationCases) test(
  `cold persistent pre-entry recovery: ${name}`,
  {timeout:30_000},
  t=>runCase(t, name, cold),
);
test(
  'minimized hidden native view acknowledges a fresh profile before restoring visibility',
  {timeout:30_000},
  t=>runCase(t, hiddenViewMinimizedCase, hiddenView),
);

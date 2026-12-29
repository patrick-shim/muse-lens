// Posts that are opened by their address, and pages that are loaded again.
import assert from 'node:assert/strict';
import { runCase, test } from './navigation/run.mjs';

function carouselReload({ result }) {
  assert.equal(result.anchorRead, 'found');
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert(
    result.postReadiness.every(
      (status) =>
        status.route_matches &&
        !status.document_loading &&
        status.has_main &&
        status.has_article,
    ),
  );
  assert.deepEqual(result.beforeReload, {
    document: 1,
    activeSlides: [2],
    query: '?img_index=2',
  });
  assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
  assert.equal(result.reloadFault, undefined);
  assert.deepEqual(result.afterReload, { document: 2, activeSlides: [1], query: '' });
  assert.equal(result.afterReloadReadiness.length, 2);
  assert(
    result.afterReloadReadiness.every(
      (status) =>
        status.route_matches &&
        !status.document_loading &&
        status.has_main &&
        status.has_article,
    ),
  );
  assert.equal(result.postRequests, 2);
  assert.deepEqual(result.reloadPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}
function directWorklist({ result }) {
  assert.equal(result.directProfileRequests, 0);
  assert.equal(result.directSameContents, true);
  assert.equal(result.directGeneration, 1);
  assert.equal(result.directStaleRefused, true);
  assert.equal(result.directWrongRouteMatches, false);
  assert.deepEqual(result.directEntryRequests, [1, 1]);
  assert.equal(result.directDelayedOldFinishRefused, true);
  assert.equal(result.directInteractiveOwnership, true);
  assert.deepEqual(result.directRedirectStates, ['login', 'challenge']);
  assert.equal(result.directRateLimit, 'rate_limited');
  assert.equal(result.ownershipDocument, true);
  assert.equal(result.directCancelledRefused, true);
  assert.equal(result.directOldViewEventsRefused, true);
  assert.equal(result.directTimeoutRefused, true);
  assert.equal(result.directPrior.query, '?img_index=2');
  assert.deepEqual(result.directPrior.activeSlides, [2]);
  for (const facts of [result.directNext, result.directReset]) {
    assert.equal(facts.query, '');
    assert.deepEqual(facts.activeSlides, [1]);
    assert.equal(facts.y, 0);
    assert(facts.width > 0 && facts.height > 0);
  }
  assert(result.directNext.document > result.directPrior.document);
  assert(result.directReset.document > result.directNext.document);
  assert.deepEqual(result.directPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.equal(result.deniedRequests, 0);
}
function replacementDirect({ result }) {
  assert.equal(result.replacementInitiallyUnloaded, true);
  assert.equal(result.replacementOldContentsDestroyed, true);
  assert.equal(result.replacementDirectCommands[0].op, 'navigate');
  assert(result.replacementDirectCommands.every((command) => command.generation === 2));
  assert.deepEqual(result.replacementFirstRead, {
    beforeCommit: false,
  });
  assert.equal(result.replacementDelayedTargetResponses, 1);
  for (const samples of Object.values(result.replacementDirectReadiness)) {
    assert(samples.length >= 2);
    assert(
      samples
        .slice(-2)
        .every(
          (sample) =>
            sample.routeMatches && !sample.loading && (sample.hasMain || sample.hasArticle),
        ),
    );
  }
  assert.equal(
    result.replacementDirectCommands.filter((command) => command.op === 'reload').length,
    0,
  );
  assert.deepEqual(result.replacementDirectState.activeSlides, [1]);
  assert.equal(result.replacementDirectState.query, '');
  assert.equal(result.replacementDirectState.fixtureOwnerMatches, true);
  assert.equal(result.replacementDirectState.canonicalMatches, true);
  assert.equal(result.replacementDirectProfileRequests, 0);
  assert(
    result.replacementDirectBounds.width > 0 && result.replacementDirectBounds.height > 0,
  );
  assert.deepEqual(result.replacementDirectPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.equal(result.deniedRequests, 0);
}
function settlement({ result }) {
  assert.equal(result.readFault, 'timeout');
  assert.equal(result.deadReadFault, 'navigation_failed');
  assert.equal(result.settledQuarantine, false);
  assert.equal(result.oldContentsDestroyed, true);
  assert.equal(result.replacementReadiness.length, 2);
  assert(
    result.replacementReadiness.every(
      (facts) => facts.exactProfile && facts.ready && facts.hasMain,
    ),
  );
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.deepEqual(result.replacementPost, {
    exactPost: true,
    ready: true,
    hasArticle: true,
  });
  assert.deepEqual(result.settlementPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.equal(result.deniedRequests, 0);
}

test(
  'query-bearing owned carousel reloads its canonical first-slide document while minimized',
  { timeout: 30_000 },
  (t) => runCase(t, 'carousel-reload', carouselReload),
);
test(
  'direct worklist fresh-document ACK uses one request and refuses stale, redirected or uncertain loads while minimized',
  { timeout: 30_000 },
  (t) => runCase(t, 'direct-worklist', directWorklist),
);
test(
  'replacement direct canonical entry loads before reading the new minimized view',
  { timeout: 30_000 },
  (t) => runCase(t, 'replacement-direct', replacementDirect),
);
test(
  'timed-out read settles before dead-frame refusal and guarded replacement reacquires a fresh owned profile',
  { timeout: 30_000 },
  (t) => runCase(t, 'settlement', settlement),
);

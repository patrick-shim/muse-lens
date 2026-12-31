// A post that is opened from the list.
import assert from 'node:assert/strict';
import { summaryCase } from './navigation/fixtures.mjs';
import { runCase, test } from './navigation/run.mjs';

function anchor({ result }) {
  assert.equal(result.anchorRead, 'found');
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.equal(result.anchorAcknowledgementFault, undefined);
  assert(result.anchorMilliseconds < 750);
  assert.equal(result.postRequests, 1);
  assert.equal(result.postReadiness.length, 2);
  assert(
    result.postReadiness.every(
      (status) =>
        status.route_matches &&
        !status.document_loading &&
        status.has_main &&
        status.has_article,
    ),
  );
  assert.equal(
    result.navigationEvents.filter(
      (event) => event.event === 'commit' && !event.requestedProfile,
    ).length,
    1,
  );
  assert.equal(
    result.navigationEvents.some((event) => event.event === 'fail'),
    false,
  );
}
function splitNext({ result }) {
  assert.equal(result.anchorRead, 'found');
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.equal(result.preparation.length, 5);
  assert(Object.values(result.scopedPublication).every((value) => value === true));
  assert.equal(result.semanticDiagnostics.restored, true);
  assert.equal(result.semanticMissingAuthor.missing, 'owner_missing');
  assert.equal(result.semanticMissingAuthor.changed, 'unavailable');
  assert.deepEqual(
    result.preparation.map((entry) => entry.acknowledgement),
    ['not_visible', 'revealed', 'revealed', 'revealed', 'not_visible'],
  );
  assert(
    result.preparation.every(
      (entry) =>
        entry.after.candidateCount === (entry.name === 'split-feasible' ? 0 : 1) &&
        entry.after.proofSame,
    ),
  );
  assert.equal(result.preparation[0].after.y, 0);
  assert.equal(result.preparation[4].after.y, 0);
  assert.deepEqual(result.preparationPresentation, {
    hidden: true,
    minimized: true,
    focused: false,
    anyFocusedWindow: false,
    focusEvents: 0,
  });
  assert.equal(result.deniedRequests, 0);
}
function sharedPost({ result }) {
  assert.equal(result.associationProvided, true);
  assert.equal(result.sharedOwnershipSkip, 'possible_collaborator');
  assert.equal(result.sharedCanonical.kind, 'photo');
  assert.equal(result.sharedCanonical.selectedOwnerOnly, true);
  assert.equal(result.sharedNext, 'clicked');
  assert.deepEqual(result.sharedFinal, {
    photo: true,
    next: false,
    sourceChanged: true,
    selectedOwnerOnly: true,
    clicks: 1,
  });
  assert.equal(result.sharedRefusals.length, 18);
  assert(result.sharedRefusals.every((facts) => facts.refused));
  assert.deepEqual(result.sharedManual, { blocked: true, count: 0 });
  assert.deepEqual(
    result.primaryProofs.map(({ name, next, final }) => [name, next, final]),
    [
      ['primary_pair', 'clicked', result.sharedFinal],
      ['sponsored_primary', 'clicked', result.sharedFinal],
    ],
  );
  assert.equal(result.primaryRefusals.length, 5);
  assert(Object.values(result.videoIdentity).every((value) => value === true));
  assert.equal(result.sharedMetadata.length, 13);
  assert(result.sharedMetadata.slice(0, 2).every(({ next }) => next === 'clicked'));
  assert(result.sharedMetadata.slice(2).every(({ refused }) => refused));
  assert.equal(result.sharedHiddenLinks.length, 22);
  assert(result.sharedHiddenLinks.slice(0, 7).every(({ accepted }) => accepted));
  assert(result.sharedHiddenLinks.slice(7).every(({ accepted }) => !accepted));
  assert.equal(result.sharedPublicationBounds.length, 7);
  assert.equal(result.sharedPublicationBounds[0].kind, 'photo');
  assert(result.sharedPublicationBounds.slice(1).every((facts) => facts.kind === 'loading'));
  assert.equal(result.sharedDiagnostics.length, 15);
  assert.equal(result.sharedSummary.viewport, 354);
  assert.equal(result.sharedSummary.next, 'clicked');
  assert.deepEqual(result.sharedSummary.final, result.sharedFinal);
  assert.equal(result.sharedSummaryGap.boxGap, 35);
  assert.equal(result.sharedSummaryGap.textGap, 35);
  assert.deepEqual(result.sharedSummaryAudioGap, result.sharedSummaryGap);
  assert.equal(result.sharedSummaryReveal.acknowledgement, 'not_visible');
  assert.equal(result.sharedCountGeometry.length, 4);
  assert(
    result.sharedDiagnostics.every(
      (facts) => facts.unchanged && facts.immutable && facts.numeric,
    ),
  );
  assert.deepEqual(result.sharedPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.doesNotMatch(
    JSON.stringify(result),
    /fixture_original|loading_fixture|blob:|published_at|signature"|https:\/\//,
  );
}
function summary({ result }) {
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.equal(result.summaryQualified, true);
  assert.deepEqual(result.summaryOpenWindow.filter(({ variant }) => variant !== 'short_deadline'), [
    { variant: 'late', stage: 'resolved' },
    { variant: 'transient_overlap', stage: 'resolved' },
    { variant: 'persistent_overlap', stage: 'popup_not_recognized' },
    { variant: 'already_expired', stage: 'preclose_deadline' },
  ]);
  assert.equal(result.summaryOpenWindow.length, 5);
  assert(result.namedPair > 10);
}

test(
  'owned production anchor click acknowledges across a genuine post document navigation',
  { timeout: 30_000 },
  (t) => runCase(t, 'anchor', anchor),
);
test(
  'split Next preparation preserves author proof at compact viewport boundaries',
  { timeout: 30_000 },
  (t) => runCase(t, 'split-next', splitNext),
);
test(
  'canonical split media keeps primary and collaborator ownership separate',
  { timeout: 30_000 },
  (t) => runCase(t, 'shared-canonical', sharedPost),
);
test(
  'summarized collaborators prove ownership only after a guarded dialog close',
  { timeout: 45_000 },
  (t) => runCase(t, summaryCase, summary),
);

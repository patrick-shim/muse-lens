// The list of a profile.
import assert from 'node:assert/strict';
import {
  expectedMembershipCandidates, expectedMembershipState, historyCases, membershipCases, membershipCodes,
} from './navigation/fixtures.mjs';
import { runCase, test } from './navigation/run.mjs';

function roundTrip({ result }) {
  assert.equal(result.anchorAcknowledgement, 'clicked');
  assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
  assert.equal(result.historyAcknowledgement, 'back_started');
  assert.equal(
    result.historyRoundTrip.afterReload.count,
    result.historyRoundTrip.afterClick.count,
  );
  assert.equal(
    result.historyRoundTrip.afterReload.index,
    result.historyRoundTrip.afterClick.index,
  );
  assert.deepEqual(result.historyRoundTrip.afterReload.entries, [
    'profile',
    'canonical_post',
  ]);
  assert.equal(
    result.historyRoundTrip.afterBack.route,
    'profile',
    'one Back must return to the owned profile',
  );
  assert.equal(result.historyRoundTrip.afterBack.index, 0);
  assert.equal(result.historyRoundTrip.returnKind, 'reconstructed_grid');
}
function scroll({ result }) {
  assert.equal(result.scrollAcknowledgement, 'scrolled');
  assert.equal(result.scrollBefore.y, 0);
  assert.equal(result.scrollBefore.hydrated, 0);
  assert(result.scrollAfter.y - result.scrollBefore.y > 1);
  assert(Math.abs(result.scrollAfter.y - result.scrollTarget) <= 2);
  assert.equal(result.scrollAfter.hydrated, 1);
  assert(result.scrollAfter.intersections >= 1);
  assert.deepEqual(result.scrollPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}
function membershipDiagnostics({ result }) {
  assert.deepEqual(result.membershipAuthority, {
    unresolvedFirst: true,
    promotedVerified: true,
    positionsStable: true,
    promotionParity: true,
    unknownCoverage: true,
    unknownHasNoAuthority: true,
  });
  assert.equal(result.membership.length, membershipCases.length);
  for (const [index, [name, code]] of membershipCases.entries()) {
    const observed = result.membership[index];
    assert.equal(observed.name, name);
    assert.equal(observed.equal, true);
    assert.equal(observed.decision, expectedMembershipState(code));
    assert.equal(observed.accepted, code === 'admitted');
    assert.equal(observed.gridAdmitted, code === 'admitted');
    assert.equal(observed.refused, code !== 'admitted');
    assert.deepEqual(observed.codes, [code]);
    assert(observed.codes.every((value) => membershipCodes.has(value)));
    assert.deepEqual(observed.candidates, expectedMembershipCandidates(name, code));
    assert.equal(observed.aggregateReason, 1);
    assert.equal(observed.exactDefault, true);
    assert.equal(observed.traceExceptionParity, true);
    assert.equal(observed.sharedPositions, true);
    assert.equal(observed.coverageIncomplete, code.startsWith('factory_'));
    assert.deepEqual(
      observed.unresolved,
      expectedMembershipState(code) === 'unresolved'
        ? [['LoadingFixtureOne', 1, 'grid_membership_unresolved']]
        : [],
    );
    assert.equal(observed.thrown, 1);
    assert.equal(observed.unchanged, true);
    assert.equal(observed.completeImages, 3);
    assert.equal(observed.wrappers, 4);
    assert.equal(
      observed.compositeParts,
      name.startsWith('three_') ? 3 : name === 'factory' ? 5 : 4,
    );
  }
  assert.doesNotMatch(
    JSON.stringify(result.membership),
    /PRIVATE|fixture_foreign|instagram|https|data:image|<|>/i,
  );
}

for (const [name, spa, query] of historyCases)
  test(
    `owned ${spa ? 'SPA' : 'document'} ${query ? 'query-bearing' : 'canonical'} carousel returns to its profile after fresh canonical restart and one Back`,
    { timeout: 30_000 },
    (t) => runCase(t, name, roundTrip),
  );
test(
  'production smooth profile scroll advances real offset and hydrates posts while minimized',
  { timeout: 30_000 },
  (t) => runCase(t, 'scroll', scroll),
);
test(
  'membership diagnostics preserve genuine four-wrapper admission and representative refusals',
  { timeout: 30_000 },
  (t) => runCase(t, 'membership-diagnostics', membershipDiagnostics),
);

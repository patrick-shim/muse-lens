// Pages that Instagram refuses, and posts that are gone.
import assert from 'node:assert/strict';
import { membershipNetworkCase, networkRateLimitCase } from './navigation/fixtures.mjs';
import { runCase, test } from './navigation/run.mjs';

function httpRateLimit({ result }) {
  assert.equal(result.http200.state, 'ok');
  assert.equal(result.http429.state, 'rate_limited');
  assert.equal(result.http429.timing.status, 429);
  assert.equal(result.staleSPA.state, 'ok');
  assert.equal(result.staleSPA.timing.routeMatches, false);
  assert.deepEqual(result.ratePresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  const { 'fr fr': french, 'zh-Hant fr': other, ...unclear } = result.languages;
  assert.deepEqual([french, other], ['language', 'language']);
  assert.deepEqual([...new Set(Object.values(unclear))], ['ok']);
  assert.equal(Object.keys(unclear).length, 10);
  assert.equal(result.deniedRequests, 0);
}
function networkRateLimit({ loopbackRequests, result }) {
  assert.equal(loopbackRequests, 1);
  assert.equal(result.loopback429, 'network');
  assert.deepEqual(result.loopbackPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}
function membershipNetwork({ loopbackRequests, result }) {
  assert.equal(loopbackRequests,7);
  assert.deepEqual(result.membershipBindings.map(value=>value.status),[200,404,410]);
  assert.equal(result.membershipMetadata.length,102);
  assert.deepEqual(result.membershipPresentation,{minimized:true,focused:false,focusEvents:0});
}

test('current-document HTTP429 status stops as rate limited', { timeout: 30_000 }, (t) =>
  runCase(t, 'http-rate-limit', httpRateLimit),
);
test('minimized HTTPS loopback verifies network HTTP429 and Retry-After', { timeout: 30_000 }, (t) =>
  runCase(t, networkRateLimitCase, networkRateLimit),
);
test('minimized HTTPS membership metadata ignores bind fresh 200/404/410 without granting media authority', {timeout:30_000}, t=>runCase(t, membershipNetworkCase, membershipNetwork));

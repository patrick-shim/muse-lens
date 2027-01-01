// The suite in tests/soak collects at any time of the day, because its server is given a time zone
// in which it is noon.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { minuteIn, noonZone } from '../tests/soak/world/zone.mjs';

test('whenever a run starts, it is about noon for its server', () => {
  const day = Date.parse('2026-12-28T00:00:00Z');
  for (let hour = 0; hour < 24; hour++) {
    for (const minute of [0, 59]) {
      const at = day + (hour * 60 + minute) * 60_000;
      assert.equal(minuteIn(noonZone(at), at), 12 * 60 + minute, noonZone(at));
    }
  }
  assert.deepEqual([0, 3, 12, 23].map((hour) => noonZone(day + hour * 3_600_000)), ['Etc/GMT-12', 'Etc/GMT-9', 'Etc/UTC', 'Etc/GMT+11']);
});

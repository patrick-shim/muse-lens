// What `dependencies.mjs` makes of the answers of cargo-audit and npm. It asks no network.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EXCEPTIONS, ofCargo, ofNpm, open } from './dependencies.mjs';

test('a hole is said once, and not when it was there before or has a reason', () => {
  const now = [
    { file: 'a/Cargo.lock', package: 'old', hole: 'R-1' },
    { file: 'a/Cargo.lock', package: 'new', hole: 'R-2' },
    { file: 'a/Cargo.lock', package: 'new', hole: 'R-2' },
    { file: 'a/Cargo.lock', package: 'unused', hole: 'R-3' },
    { file: 'b/Cargo.lock', package: 'unused', hole: 'R-3' },
  ];
  const exceptions = [{ file: 'a/Cargo.lock', hole: 'R-3' }];
  // A reason counts for its own lock file only.
  assert.deepEqual(open(now, [now[0]], exceptions), ['a/Cargo.lock: new R-2', 'b/Cargo.lock: unused R-3']);
  assert.equal(open(now, [], exceptions).length, 3);
});

test('the answers of cargo-audit and npm are read', () => {
  const cargo = { vulnerabilities: { list: [{ package: { name: 'x' }, advisory: { id: 'R-1' } }] }, warnings: { unmaintained: [{}] } };
  assert.deepEqual(ofCargo('Cargo.lock', cargo), [{ file: 'Cargo.lock', package: 'x', hole: 'R-1' }]);
  const npm = {
    vulnerabilities: {
      // `y` is told only because it uses `x`.
      y: { via: ['x'] },
      x: { via: [{ name: 'x', severity: 'high', url: 'https://github.com/advisories/G-1' }, { name: 'x', severity: 'low', url: 'https://github.com/advisories/G-2' }] },
    },
  };
  assert.deepEqual(ofNpm('package-lock.json', npm), [{ file: 'package-lock.json', package: 'x', hole: 'G-1' }]);
});

test('every exception has a reason', () => {
  for (const { file, hole, unbuilt, why } of EXCEPTIONS) assert.ok(file && hole && unbuilt && why.length > 20, hole);
});

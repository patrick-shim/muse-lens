// What the two systems answer the host, as far as it can be checked on any of them.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mac } from '../../out/test/host/mac/system.mjs';
import { windows } from '../../out/test/host/windows/system.mjs';

test('our programs get only what they need from the environment', () => {
  process.env['MUSELENS_PRIVATE_FIXTURE'] = 'must-not-inherit';
  try {
    assert.equal(mac.programs.environment().PATH, '/usr/bin:/bin');
    assert.match(windows.programs.environment().MUSELENS_HOST_OS_VERSION, /^\d+\.\d+/);
    for (const system of [mac, windows])
      assert.equal(system.programs.environment().MUSELENS_PRIVATE_FIXTURE, undefined);
  } finally {
    delete process.env['MUSELENS_PRIVATE_FIXTURE'];
  }
});

test('an engine is asked first and killed last, and Windows is asked by the word', () => {
  for (const [system, first] of [[mac, 'SIGINT'], [windows, 'word']]) {
    const { endings } = system.programs;
    assert.deepEqual([endings[0].after, endings[0].by], [0, first]);
    assert.equal(endings.at(-1).by, 'SIGKILL');
    assert.ok(endings.at(-1).after >= 60_000);
    assert.ok(endings.every((ending, n) => n === 0 || ending.after > endings[n - 1].after));
  }
});

test('a path of the computer never stays in a message', () => {
  const clean = (system, text) => text.replace(system.programs.localPaths, '…');
  assert.equal(clean(mac, 'cannot open /Users/name/file now'), 'cannot open … now');
  assert.equal(clean(windows, 'cannot open C:\\Users\\name\\file now'), 'cannot open … now');
  assert.equal(clean(windows, 'cannot open \\\\nas\\share now'), 'cannot open … now');
});

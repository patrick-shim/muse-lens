import assert from 'node:assert/strict';
import { test } from 'node:test';
import { defaultRouting, routingSettings } from '../../out/test/host/windows/caption-routing.mjs';

test('automatic slots bind exact private origins, models, digests and consent independently', async () => {
  const settings = {
    enabled: true,
    threshold: null,
    targets: [
      {
        id: 0,
        origin: 'http://127.0.0.1:11434',
        model: 'qwen4:35b-a3b',
        digest: 'a'.repeat(64),
        approved: true,
      },
      { id: 1, origin: '', model: '', digest: '', approved: false },
      {
        id: 2,
        origin: 'http://192.168.0.12:11434',
        model: 'qwen3.5:4b',
        digest: 'b'.repeat(64),
        approved: true,
      },
    ],
  };
  assert.deepEqual(routingSettings(settings), settings);
  const defaults = defaultRouting();
  assert.deepEqual(routingSettings(defaults), defaults);
  assert.equal(defaults.targets.filter((t) => t.approved).length, 1);
  assert.equal(defaults.targets[0].origin, 'http://127.0.0.1:11434');
  assert.equal(defaults.targets[0].digest, '');
  for (const changes of [
    { id: 1 },
    { origin: 'http://example.com:11434' },
    { origin: 'http://10.example.com:11434' },
    { origin: 'http://8.8.8.8:11434' },
    { origin: 'http://192.168.0.12:11434/' },
    { origin: 'http://user:secret@192.168.0.12:11434' },
    { origin: 'http://192.168.0.12:11434?token=secret' },
    { digest: 'invalid' },
    { model: ' model ' },
  ]) {
    const invalid = structuredClone(settings);
    Object.assign(invalid.targets[0], changes);
    assert.throws(() => routingSettings(invalid));
  }
  const invalid = structuredClone(settings);
  invalid.targets[1].approved = true;
  assert.throws(() => routingSettings(invalid));
  assert.throws(() => routingSettings({ ...settings, key: 'secret' }));
  assert.throws(() => routingSettings({ ...settings, threshold: 0 }));
});

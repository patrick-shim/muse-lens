import test from 'node:test';
import assert from 'node:assert/strict';
import { executableIdentities, rewriteExecutableIdentity, verifyExecutableIdentity } from '../scripts/executable-identity.mjs';
const app = 'kr.co.neostation.InstagramScrapper';
function thin(arch, seed = 1) {
  const bytes = Buffer.alloc(64, 0);
  bytes.writeUInt32LE(0xfeedfacf);
  bytes.writeUInt32LE(arch === 'arm64' ? 0x0100000c : 0x01000007, 4);
  bytes.writeUInt32LE(2, 12);
  bytes.writeUInt32LE(1, 16);
  bytes.writeUInt32LE(24, 20);
  bytes.writeUInt32LE(0x1b, 32);
  bytes.writeUInt32LE(24, 36);
  bytes.fill(seed, 40, 56);
  return bytes;
}
function universal(a, b) {
  const bytes = Buffer.alloc(48 + a.length + b.length);
  bytes.writeUInt32BE(0xcafebabe);
  bytes.writeUInt32BE(2, 4);
  for (const [at, cpu, start, slice] of [[8, 0x0100000c, 48, a], [28, 0x01000007, 48 + a.length, b]]) {
    bytes.writeUInt32BE(cpu, at);
    bytes.writeUInt32BE(start, at + 8);
    bytes.writeUInt32BE(slice.length, at + 12);
    slice.copy(bytes, start);
  }
  return bytes;
}
test('thin arm64/x64 identities are deterministic, app/role/source bound and UUID-only edits', () => {
  for (const arch of ['arm64', 'x86_64']) {
    const source = thin(arch), original = Buffer.from(source);
    const result = rewriteExecutableIdentity(source, app, 'main');
    assert.deepEqual(source, original);
    assert.deepEqual(result, rewriteExecutableIdentity(source, app, 'main'));
    assert.deepEqual(result.bytes.subarray(0, 40), source.subarray(0, 40));
    assert.deepEqual(result.bytes.subarray(56), source.subarray(56));
    assert.notEqual(result.identities[0].uuid, result.identities[0].original);
    for (const other of [rewriteExecutableIdentity(source, app, 'helper'),
      rewriteExecutableIdentity(source, app + '.other', 'main'),
      rewriteExecutableIdentity(thin(arch, 2), app, 'main')])
      assert.notEqual(result.identities[0].uuid, other.identities[0].uuid);
    verifyExecutableIdentity(result.bytes, result.identities);
  }
});
test('final Universal main and all helper roles retain distinct expected identities', () => {
  const uuids = new Set();
  for (const role of ['main', 'Scrapper Helper', 'Scrapper Helper (GPU)', 'Scrapper Helper (Renderer)', 'Scrapper Helper (Plugin)']) {
    const a = rewriteExecutableIdentity(thin('arm64'), app, role);
    const b = rewriteExecutableIdentity(thin('x86_64'), app, role);
    const merged = universal(a.bytes, b.bytes), expected = [...a.identities, ...b.identities];
    verifyExecutableIdentity(merged, expected);
    for (const item of executableIdentities(merged)) {
      assert.equal(uuids.has(item.uuid), false);
      uuids.add(item.uuid);
    }
    const tampered = Buffer.from(merged); tampered[88] ^= 1;
    assert.throws(() => verifyExecutableIdentity(tampered, expected));
  }
  assert.equal(uuids.size, 10);
});
test('reject malformed, missing, duplicate, non-executable and overlapping slices', () => {
  const mutations = [b => b.writeUInt32LE(6, 12), b => b.writeUInt32LE(0, 16),
    b => b.writeUInt32LE(25, 36), b => b.writeUInt32LE(0xff, 20),
    b => b.fill(0, 40, 56), b => b.writeUInt32LE(0x99, 4)];
  for (const mutate of mutations) { const bytes = thin('arm64'); mutate(bytes); assert.throws(() => executableIdentities(bytes)); }
  for (let size = 0; size < 56; size++) assert.throws(() => executableIdentities(thin('arm64').subarray(0, size)));
  const overlapping = universal(thin('arm64'), thin('x86_64'));
  overlapping.writeUInt32BE(48, 36);
  assert.throws(() => executableIdentities(overlapping));
  const duplicate = universal(thin('arm64'), thin('arm64'));
  duplicate.writeUInt32BE(0x0100000c, 28);
  assert.throws(() => executableIdentities(duplicate));
  const commands = Buffer.alloc(80); thin('arm64').copy(commands);
  commands.writeUInt32LE(2, 16); commands.writeUInt32LE(48, 20);
  commands.writeUInt32LE(0x1b, 56); commands.writeUInt32LE(24, 60); commands.fill(2, 64, 80);
  assert.throws(() => executableIdentities(commands));
});

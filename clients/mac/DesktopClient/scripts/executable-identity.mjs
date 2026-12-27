import { createHash } from 'node:crypto';

const fail = () => { throw Error('Invalid MuseLens executable identity'); };
export function executableIdentities(bytes) {
  const ranges = [];
  if (bytes.length < 32) fail();
  const magic = bytes.readUInt32BE(0);
  if (magic === 0xcafebabe || magic === 0xcafebabf) {
    const wide = magic === 0xcafebabf;
    const count = bytes.readUInt32BE(4), stride = wide ? 32 : 20;
    if (count !== 2 || bytes.length < 8 + count * stride) fail();
    for (let i = 0; i < count; i++) {
      const at = 8 + i * stride;
      const start = wide ? Number(bytes.readBigUInt64BE(at + 8)) : bytes.readUInt32BE(at + 8);
      const size = wide ? Number(bytes.readBigUInt64BE(at + 16)) : bytes.readUInt32BE(at + 12);
      if (!Number.isSafeInteger(start) || !Number.isSafeInteger(size) ||
          start < 8 + count * stride || size < 32 || start + size > bytes.length ||
          ranges.some(r => start < r.end && start + size > r.start)) fail();
      ranges.push({ start, end: start + size, cpu: bytes.readUInt32BE(at) });
    }
  } else ranges.push({ start: 0, end: bytes.length });
  const identities = [];
  for (const { start, end, cpu } of ranges) {
    if (bytes.readUInt32LE(start) !== 0xfeedfacf || bytes.readUInt32LE(start + 12) !== 2) fail();
    const actualCpu = bytes.readUInt32LE(start + 4);
    const arch = actualCpu === 0x0100000c ? 'arm64' : actualCpu === 0x01000007 ? 'x86_64' : null;
    if (!arch || (cpu !== undefined && cpu !== actualCpu) || identities.some(x => x.arch === arch)) fail();
    const count = bytes.readUInt32LE(start + 16), size = bytes.readUInt32LE(start + 20);
    const limit = start + 32 + size;
    if (!count || count > Math.floor(size / 8) || limit > end) fail();
    let cursor = start + 32, identity;
    for (let i = 0; i < count; i++) {
      if (cursor + 8 > limit) fail();
      const command = bytes.readUInt32LE(cursor), length = bytes.readUInt32LE(cursor + 4);
      if (length < 8 || length % 8 || cursor + length > limit) fail();
      if (command === 0x1b) {
        if (identity || length !== 24) fail();
        const offset = cursor + 8, uuid = bytes.subarray(offset, offset + 16).toString('hex');
        if (/^0+$/.test(uuid)) fail();
        identity = { arch, uuid, offset };
      }
      cursor += length;
    }
    if (!identity || cursor !== limit) fail();
    identities.push(identity);
  }
  return identities;
}

export function rewriteExecutableIdentity(input, appIdentifier, role) {
  if (!appIdentifier || !role) fail();
  const bytes = Buffer.from(input);
  const identities = executableIdentities(bytes).map(({ arch, uuid, offset }) => {
    const replacement = createHash('sha256').update(JSON.stringify([
      'muselens-executable-identity-v1', appIdentifier, role, arch, uuid,
    ])).digest().subarray(0, 16);
    replacement[6] = (replacement[6] & 15) | 0x80;
    replacement[8] = (replacement[8] & 63) | 0x80;
    replacement.copy(bytes, offset);
    return { arch, original: uuid, uuid: replacement.toString('hex') };
  });
  return { bytes, identities };
}

export function verifyExecutableIdentity(bytes, expected) {
  const actual = executableIdentities(bytes);
  if (actual.length !== expected.length || actual.some(value =>
    !expected.some(item => item.arch === value.arch && item.uuid === value.uuid))) fail();
  return actual;
}

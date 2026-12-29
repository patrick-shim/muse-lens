import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmod, copyFile, lstat, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// What both systems have in common.
const shared = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', 'shared');
const [binaryArgument, outputArgument] = process.argv.slice(2);
assert(binaryArgument && outputArgument, 'Provide processor and private owned output directory.');
const binary = await realpath(binaryArgument), output = await realpath(outputArgument), information = await lstat(output);
assert(information.isDirectory() && information.uid === process.getuid() && (information.mode & 0o777) === 0o700);
const temporary = await mkdtemp(join(output, 'inspection-check.')); await chmod(temporary, 0o700);
// Deliberately absent resources prove diagnostic inspection does not load models.
const resources = join(temporary, 'no-model-resources');
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
let id = 0, checks = 0;
function inspect(args) { return { v:1, type:'request', id:++id, generation:0, op:'inspect_image', args, timeout:30 }; }
function run(frames, expectedExit = 0) {
  const result = spawnSync(binary, ['--resources', resources], {
    input:frames.map(frame => JSON.stringify(frame) + '\n').join(''),
    env:{ PATH:'/usr/bin:/bin' }, timeout:30000, maxBuffer:1048576, encoding:'utf8'
  });
  assert.ifError(result.error); assert.equal(result.status, expectedExit); assert.equal(result.signal, null);
  assert.equal(result.stderr, expectedExit === 0 ? '' : 'Native processing protocol failed.\n');
  checks++;
  return result.stdout.trim().split('\n').filter(Boolean).map(line => JSON.parse(line));
}
async function args(path, declared_mime) {
  const bytes = await readFile(path);
  return { path, declared_mime, expected_sha256:hash(bytes), expected_byte_size:bytes.length };
}
try {
  const human = join(temporary, 'human.jpg'); await copyFile(join(shared, 'Tests/Fixtures/person-nasa.jpg'), human); await chmod(human, 0o600);
  const original = await readFile(human), valid = await args(human, 'image/jpeg');
  const frames = [inspect(valid), inspect({ ...valid, declared_mime:'application/octet-stream' }),
    inspect({ ...valid, expected_sha256:'0'.repeat(64) }), inspect({ ...valid, expected_byte_size:valid.expected_byte_size + 1 }),
    inspect({ ...valid, declared_mime:'image/png' })];
  const truncated = join(temporary, 'truncated.jpg');
  await writeFile(truncated, Buffer.concat([original.subarray(0, original.length / 2), Buffer.from([255,217])]), { mode:0o600 });
  frames.push(inspect(await args(truncated, 'image/jpeg')));
  // Incomplete PNG framing and invalid compressed data both refuse inspection.
  const png = join(temporary, 'incomplete.png');
  await writeFile(png, Buffer.from('89504e470d0a1a0a0000000d4948445200000001000000010802000000907753de', 'hex'), { mode:0o600 });
  frames.push(inspect(await args(png, 'image/png')));
  const replies = run(frames); assert.equal(replies.length, frames.length);
  for (let index = 0; index < replies.length; index++) {
    const reply = replies[index]; assert.equal(reply.id, frames[index].id); assert.equal(reply.generation, 0);
    assert.equal(reply.v, 1); assert.equal(reply.type, 'response');
    assert.deepEqual(Object.keys(reply).sort(), ['v','type','id','generation','ok', index < 2 ? 'result' : 'code'].sort());
    if (index < 2) {
      assert.equal(reply.ok, true); const facts = JSON.parse(reply.result);
      assert.deepEqual(Object.keys(facts).sort(), ['mime','width','height','byte_size','sha256'].sort());
      assert.equal(facts.mime, 'image/jpeg'); assert.equal(facts.width, 548); assert.equal(facts.height, 342);
      assert.equal(facts.sha256, valid.expected_sha256); assert.equal(facts.byte_size, original.length);
    } else { assert.equal(reply.ok, false); assert.equal(reply.code, 'processing_failed'); }
    checks++;
  }
  run([inspect({ ...valid, policy:{} })], 1);
  run([{ ...inspect(valid), generation:1 }], 1);
  await chmod(human, 0o644);
  const [unsafe] = run([inspect(valid)]); assert.equal(unsafe.ok, false); assert.equal(unsafe.code, 'processing_failed'); checks++;
  assert.deepEqual(await readFile(human), original);
  console.log(`native-inspection passed checks=${checks} bound-original=true full-decode=true policy=false inference=false network=false`);
} finally {
  await rm(temporary, { recursive:true, force:true }); await assert.rejects(lstat(temporary), { code:'ENOENT' });
}

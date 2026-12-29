import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmod, copyFile, link, lstat, mkdtemp, readFile, realpath, rm, symlink, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

// Isolated original files only; never production credentials, network or recovery.
// What both systems have in common.
const shared = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', 'shared');
const [binaryArgument, outputArgument, group = "inference", resourcesArgument] = process.argv.slice(2);
assert(["inference","integrity","protocol"].includes(group));
assert(binaryArgument && outputArgument, 'Provide processor and private owned output directory.');
const binary = await realpath(binaryArgument), output = await realpath(outputArgument);
const outputInfo = await lstat(output);
assert(outputInfo.isDirectory() && outputInfo.uid === process.getuid() && (outputInfo.mode & 0o777) === 0o700);
const resources = resourcesArgument ? await realpath(resourcesArgument) : join(shared, 'Resources');
const manifest = JSON.parse(await readFile(join(resources, 'native-processing.json'),'utf8'));
const temporary = await mkdtemp(join(output, 'analysis-check.'));
await chmod(temporary, 0o700);
const children = new Set();
let assertions = 0;
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
function crc32(bytes) {
  let value = 0xffffffff;
  for (const byte of bytes) {
    value ^= byte;
    for (let bit = 0; bit < 8; bit++) value = (value >>> 1) ^ ((value & 1) ? 0xedb88320 : 0);
  }
  return (value ^ 0xffffffff) >>> 0;
}
function chunk(kind, bytes) {
  const content = Buffer.concat([Buffer.from(kind), bytes]), length = Buffer.alloc(4), crc = Buffer.alloc(4);
  length.writeUInt32BE(bytes.length); crc.writeUInt32BE(crc32(content));
  return Buffer.concat([length, content, crc]);
}
function blankPNG() {
  const width = 320, height = 256, header = Buffer.alloc(13), rows = Buffer.alloc((width * 3 + 1) * height, 255);
  header.writeUInt32BE(width); header.writeUInt32BE(height, 4); header[8] = 8; header[9] = 2;
  for (let row = 0; row < height; row++) rows[row * (width * 3 + 1)] = 0;
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]), chunk('IHDR', header), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}
// Two equal frames of a white square, in one PNG.
function animatedPNG() {
  const side = 64, header = Buffer.alloc(13), rows = Buffer.alloc((side * 3 + 1) * side, 255), number = (...values) => {
    const bytes = Buffer.alloc(values.length * 4); values.forEach((value, i) => bytes.writeUInt32BE(value, i * 4)); return bytes;
  };
  header.writeUInt32BE(side); header.writeUInt32BE(side, 4); header[8] = 8; header[9] = 2;
  for (let row = 0; row < side; row++) rows[row * (side * 3 + 1)] = 0;
  const pixels = deflateSync(rows), control = order => chunk('fcTL', Buffer.concat([number(order, side, side, 0, 0), Buffer.from([0,1,0,10,0,0])]));
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]), chunk('IHDR', header), chunk('acTL', number(2, 0)), control(0), chunk('IDAT', pixels),
    control(1), chunk('fdAT', Buffer.concat([number(2), pixels])), chunk('IEND', Buffer.alloc(0))]);
}
function client() {
  const child = spawn(binary, ['--resources', resources], { stdio: ['pipe', 'pipe', 'pipe'], env: { PATH: '/usr/bin:/bin' } });
  children.add(child);
  const responses = [], waiters = [];
  let buffer = '', diagnostics = '', lastID = 0;
  child.stdout.setEncoding('utf8'); child.stderr.setEncoding('utf8');
  child.stderr.on('data', data => { diagnostics += data; assert(diagnostics.length <= 2048); });
  child.stdout.on('data', data => {
    buffer += data; assert(buffer.length < 1048576);
    while (buffer.includes('\n')) {
      const newline = buffer.indexOf('\n'); const line = buffer.slice(0, newline); buffer = buffer.slice(newline + 1);
      const response = JSON.parse(line); if (waiters.length) waiters.shift()(response); else responses.push(response);
    }
  });
  const exit = new Promise((accept, reject) => { child.once('error', reject); child.once('exit', (code, signal) => { children.delete(child); accept({ code, signal }); }); });
  return {
    child, exit,
    async request(op, args = {}) {
      const id = ++lastID;
      const result = new Promise(accept => { if (responses.length) accept(responses.shift()); else waiters.push(accept); });
      child.stdin.write(JSON.stringify({ v:1, type:'request', id, generation:0, op, args, timeout:600 }) + '\n');
      const response = await Promise.race([result, exit.then(() => { throw new Error('Native processor exited before response.'); }), new Promise((_, reject) => { const timer = setTimeout(() => reject(new Error('Native processing check deadline.')), 60000); timer.unref(); })]);
      assert.equal(response.v, 1); assert.equal(response.type, 'response'); assert.equal(response.id, id); assert.equal(response.generation, 0);
      assert.deepEqual(Object.keys(response).sort(), ['v', 'type', 'id', 'generation', 'ok', response.ok ? 'result' : 'code'].sort());
      assertions++;
      return response;
    },
    async close() {
      child.stdin.end(); const result = await exit; assert.equal(result.code, 0); assert.equal(result.signal, null);
      assert.equal(buffer, ''); assert.equal(responses.length, 0); assert.equal(diagnostics, ''); assertions++;
    }
  };
}
async function protocolRefused(line) {
  const worker = client(); worker.child.stdin.end(line);
  const result = await worker.exit; assert.equal(result.code, 1); assert.equal(result.signal, null); assertions++;
}
const policy = {
  contract_version:2,policy_sha256:'a'.repeat(64),model_manifest_sha256:manifest.model_manifest_sha256,
  analyzer_version:manifest.analyzer_version,decision_policy_version:manifest.decision_policy_version,
  person_filter:{confidence_threshold:0.4,device:'auto',max_decode_pixels:80000000}
};
async function argumentsFor(path, declared_mime, overrides = {}) {
  const bytes = await readFile(path);
  return { path, declared_mime, expected_sha256:hash(bytes), expected_byte_size:bytes.length, policy:structuredClone(policy), ...overrides };
}
try {
  if(group==='protocol') {
  const base = { v:1, type:'request', id:1, generation:0, op:'processing_readiness', args:{}, timeout:600 };
  const serialized = JSON.stringify(base);
  await protocolRefused(serialized.replace('"id":1', '"id":1,"id":2') + '\n');
  await protocolRefused(serialized.replace('"id":1', '"id":true') + '\n');
  await protocolRefused(JSON.stringify({ ...base, generation:1 }) + '\n');
  await protocolRefused(JSON.stringify({ ...base, args:{ unused:true } }) + '\n');
  await protocolRefused(JSON.stringify({ ...base, op:'evaluate' }) + '\n');
  await protocolRefused(JSON.stringify({ ...base, timeout:601 }) + '\n');
  await protocolRefused(serialized.slice(0, -1));
  await protocolRefused(' '.repeat(1048576));
  await protocolRefused(JSON.stringify({ ...base, args:{ deeplyNested:JSON.parse('['.repeat(33) + '0' + ']'.repeat(33)) } }) + '\n');
  await protocolRefused(serialized + '\n' + serialized + '\n');

  }
  if(group!=='protocol') {
  const worker = client();
  const ready = await worker.request('processing_readiness'); assert.equal(ready.ok, true);
  const readiness = JSON.parse(ready.result);
  assert(['onnx_cpu','onnx_cuda','onnx_coreml'].includes(readiness.provider)); assert.equal(readiness.model_manifest, policy.model_manifest_sha256);
  assert.equal(readiness.detector_version, policy.analyzer_version); assert.deepEqual(readiness.models,['ultralytics/yolo11n']);
  const blank = join(temporary, 'blank.png'), human = join(temporary, 'human.jpg'), original = blankPNG();
  await writeFile(blank, original, { mode:0o600 }); await copyFile(join(shared, 'Tests/Fixtures/person-nasa.jpg'), human); await chmod(human, 0o600);
  async function analyze(path, mime, overrides) {
    const args = await argumentsFor(path, mime, overrides); const reply = await worker.request('analyze_image', args);
    assert.equal(reply.ok, true); const result = JSON.parse(reply.result), evidence = result.analysis.evidence;
    assert.equal(evidence.original_sha256, args.expected_sha256); assert.equal(evidence.original_byte_size, args.expected_byte_size);
    assert.equal(result.analysis.model_manifest_sha256, policy.model_manifest_sha256);
    assert.equal(result.analysis.analyzer_version, policy.analyzer_version); assert.equal(result.analysis.had_error, false); assert(['onnx_cpu','onnx_cuda','onnx_coreml'].includes(result.analysis.runtime_provider));
    assert.equal(evidence.components.length,1);assert.equal(evidence.components[0].component,'yolo11_person');assert.equal(evidence.components[0].state,'ok');
    assert.equal(result.analysis.runtime_versions.native_decoder, 'ImageIO/CoreGraphics-sRGB-v1');
    return result;
  }
  const providers = new Set();
  if(group==='inference') {
    const objects=join(temporary,'objects.jpg');
    await copyFile(join(shared,'Tests/Fixtures/object-fruits.jpg'),objects);await chmod(objects,0o600);
    for(const device of ['auto','cpu']) {
      const selected=structuredClone(policy);selected.person_filter.device=device;
      const person=await analyze(human,'image/jpeg',{policy:selected});
      const object=await analyze(objects,'image/jpeg',{policy:selected});
      assert.equal(person.analysis.decision,'human');assert.equal(object.analysis.decision,'no_human');
      assert(person.analysis.evidence.components[0].detection_count>0);
      assert(person.analysis.evidence.components[0].score>=selected.person_filter.confidence_threshold);
      assert.equal(object.analysis.evidence.components[0].detection_count,0);
      if(device==='cpu'){assert.equal(person.analysis.runtime_provider,'onnx_cpu');assert.equal(object.analysis.runtime_provider,'onnx_cpu');}
      providers.add(person.analysis.runtime_provider);providers.add(object.analysis.runtime_provider);
    }
    assert.equal((await analyze(blank,'image/png')).analysis.decision,'no_human');
    // Policy 3: the sample has one fixed score, so the two values move around it.
    const both=(confidence_threshold,uncertain_threshold)=>({...structuredClone(policy),contract_version:3,
      decision_policy_version:'person-or-uncertain-confidence-v3',
      person_filter:{confidence_threshold,uncertain_threshold,device:'cpu',max_decode_pixels:80000000}});
    const {score}=(await analyze(human,'image/jpeg',{policy:both(0.4,0.2)})).analysis.evidence.components[0];
    assert(score>0.4&&score<0.99);
    for(const [certain,lower,decision] of [[0.4,0.2,'human'],[score+0.005,0.2,'uncertain'],[1,score+0.005,'no_human']]) {
      const {analysis}=await analyze(human,'image/jpeg',{policy:both(certain,lower)});
      assert.equal(analysis.decision,decision);assert.equal(analysis.had_error,false);
      assert.equal(analysis.decision_policy_version,'person-or-uncertain-confidence-v3');
      assert.equal(analysis.evidence.components[0].uncertain_threshold,lower);
      // Also for a photo that is not saved, so another line can be tried with it.
      assert.equal(analysis.evidence.components[0].score,score);
    }
    for(const wrong of [both(0.4,0.4),both(0.4,0),{...both(0.4,0.2),decision_policy_version:policy.decision_policy_version},
      {...both(0.4,0.2),contract_version:2}]) {
      const reply=await worker.request('analyze_image',await argumentsFor(human,'image/jpeg',{policy:wrong}));
      assert.equal(reply.ok,false);
    }
  }
  const cpu=structuredClone(policy);cpu.person_filter.device='cpu';
  // A real JPEG with an EXIF orientation tag exercises the translated ImageIO
  // transform without re-encoding the maintained original fixture.
  const jpeg = await readFile(human), exif = Buffer.from('45786966000049492a0008000000010012010300010000000600000000000000', 'hex');
  const app1 = Buffer.alloc(4); app1.writeUInt16BE(0xffe1); app1.writeUInt16BE(exif.length + 2, 2);
  const rotated = join(temporary, 'oriented.jpg'); await writeFile(rotated, Buffer.concat([jpeg.subarray(0, 2), app1, exif, jpeg.subarray(2)]), { mode:0o600 });
  const orientation = (await analyze(rotated, 'image/jpeg', { policy:cpu })).analysis.evidence;
  assert.equal(orientation.exif_orientation, 6); assert.equal(orientation.orientation_applied, true);
  assert.equal(orientation.oriented_width, orientation.source_height); assert.equal(orientation.oriented_height, orientation.source_width);
  async function refused(args) { const reply = await worker.request('analyze_image', args); assert.equal(reply.ok, false); assert.equal(reply.code, 'processing_failed'); }
  const valid = await argumentsFor(blank, 'image/png', { policy:cpu });
  await refused({ ...valid, expected_sha256:'0'.repeat(64) }); await refused({ ...valid, expected_byte_size:original.length + 1 });
  if(group==='integrity') {
  await refused({ ...valid, declared_mime:'image/jpeg' });
  const corrupt = join(temporary, 'corrupt.png'); await writeFile(corrupt, original.subarray(0, original.length / 2), { mode:0o600 });
  await refused(await argumentsFor(corrupt, 'image/png', { policy:cpu }));
  const crc = Buffer.from(original); crc[29] ^= 1; await writeFile(corrupt, crc, { mode:0o600 }); await refused(await argumentsFor(corrupt, 'image/png', { policy:cpu }));
  const brokenJPEG = join(temporary, 'broken.jpg'); await writeFile(brokenJPEG, Buffer.concat([jpeg.subarray(0, jpeg.length / 2), Buffer.from([255, 217])]), { mode:0o600 });
  await refused(await argumentsFor(brokenJPEG, 'image/jpeg', { policy:cpu }));
  const unsafe = join(temporary, 'linked.png'); await symlink(blank, unsafe); await refused({ ...valid, path:unsafe }); await rm(unsafe);
  await link(blank, unsafe); await refused({ ...valid, path:unsafe }); await rm(unsafe);
  const ancestor = join(temporary, 'ancestor'); await symlink(temporary, ancestor); await refused({ ...valid, path:join(ancestor, 'blank.png') });
  await chmod(blank, 0o644); await refused(valid); await chmod(blank, 0o600);
  const tiny = structuredClone(cpu); tiny.person_filter.max_decode_pixels = 1; await refused({ ...valid, policy:tiny });
  await refused({ ...valid, policy:{ ...cpu, person_filter:[] } });
  }
  if(group==='integrity') {
    const animated = join(temporary, 'animated.png'); await writeFile(animated, animatedPNG(), { mode:0o600 });
    const reply = await worker.request('analyze_image', await argumentsFor(animated, 'image/png', { policy:cpu })); assert.equal(reply.ok, true);
    const { analysis } = JSON.parse(reply.result), [component] = analysis.evidence.components;
    assert.equal(analysis.evidence.source_image_count, 2); assert.equal(analysis.decision, 'uncertain'); assert.equal(analysis.had_error, true);
    assert.deepEqual([component.state, component.decision, component.score, component.detection_count, component.detections, component.error_type],
      ['error', 'uncertain', null, 0, [], 'multiple_source_frames']);
  }
  assert.deepEqual(await readFile(blank), original);
  await worker.close();
  console.log(group==='inference'
    ? `native-processing passed group=inference checks=${assertions} models=1 person=true objects=true actual_providers=${[...providers].sort().join(",")} orientation=true identity-refusal=true network=false`
    : `native-processing passed group=integrity checks=${assertions} orientation=true integrity=true network=false`);
  }
  if(group==='protocol')console.log(`native-processing passed group=protocol checks=${assertions} network=false`);
} finally {
  await Promise.all([...children].map(child => new Promise(accept => { child.once('exit', accept); child.kill('SIGKILL'); })));
  await rm(temporary, { recursive:true, force:true });
  await assert.rejects(lstat(temporary), { code:'ENOENT' });
}

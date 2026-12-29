import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdtempSync, mkdirSync, rmSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { createHash, randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { homedir } from 'node:os';
import { autoCommand, configureAutomatic, readAutomatic } from '../../out/test/host/captions/computers.mjs';
import { CaptionFolder } from '../../out/test/host/captions/program.mjs';
import { files as macFiles } from '../../out/test/host/mac/files.mjs';
import { SCRIPT, assertPrivate, files as plainFiles, ofScripts } from './system.mjs';

const { captionHome } = await ofScripts('src/host/captions/computers.ts');
const { CaptionComputers } = await ofScripts('src/host/captions/desk.ts');
// Windows has no mode bits, and windows-files.mjs looks at its own private files.
const files = process.platform === 'win32' ? plainFiles : macFiles;
const NAME = 'muselens-captions';
const at = (root) => ({ root, files, program: join(root, 'Captions', NAME) });
const local = { provider: 'ollama', origin: 'http://127.0.0.1:11434', model: 'qwen4:35b-a3b' };
const chosen = { ollama_address: 'http://127.0.0.1:11434', caption_model: local.model, limit_rest_hours: 8 };
const lan = { provider: 'ollama', origin: 'http://192.168.0.11:11434', model: 'qwen4:35b-a3b' };
const docker = { provider: 'ollama', origin: 'http://192.168.0.12:11434', model: 'qwen3.5:4b' };
const account = (target) => createHash('sha256').update([target.provider, target.origin, target.model].join('\n')).digest('hex');
const command = (target = lan, patch = {}) => ({ type: 'auto-captions', action: 'save', ...target, slot: 2, threshold: null, approved: true, key: '', reuse: false, ...patch });
function fixture(t) {
  const root = mkdtempSync(join(homedir(), 'muselens-auto-test-'));
  t.after(() => rmSync(root, { recursive: true }));
  mkdirSync(join(root, 'Captions'), { mode: 0o700 });
  const archive = randomUUID();
  const slot = (target, digest) => ({ archive, ...target, digest, keyed: false, approved: target.origin === local.origin ? null : account(target) + '/' + digest });
  const book = { slots: [slot(local, 'a'.repeat(64)), slot(lan, 'b'.repeat(64)), null, null], threshold: null };
  const config = join(root, 'Captions', 'config.json');
  files.write(config, book);
  return { root, config, book, slot };
}

test('a program that cannot be started leaves nothing open', async () => {
  const timers = () => process.getActiveResourcesInfo().filter((name) => name === 'Timeout').length;
  const before = timers();
  await assert.rejects(captionHome(homedir(), join(homedir(), 'there-is-no-such-program'), chosen));
  assert.equal(timers(), before);
});

test('ordered commands bind route kinds, approval, keys and optional controls to slots', () => {
  for (const [target, slot] of [[local, 1], [lan, 2], [docker, 3]]) {
    const value = command(target, { slot });
    assert.deepEqual(autoCommand(value), value);
  }
  for (const patch of [
    { approved: false }, { key: 'test' }, { reuse: true }, { slot: 0 }, { slot: 5 },
    { slot: 4 }, { threshold: 0 }, { threshold: 301 }, { threshold: 1.5 },
    { origin: 'http://public.example' }, { origin: 'https://user@host' },
    { origin: 'https://host?query' }, { origin: 'https://host/#a' }, { model: 'vision-cloud' },
  ]) assert.throws(() => autoCommand(command(lan, patch)));
  for (const provider of ['openai', 'open_ai_compatible', 'foundry', 'claude']) {
    const target = { provider, model: 'org/model', origin: provider === 'claude' ? 'https://host/v1/messages' : 'https://host/v1/chat/completions' };
    const value = command(target, { slot: 4, key: 'example' });
    assert.deepEqual(autoCommand(value), value);
    assert.throws(() => autoCommand({ ...value, slot: 3 }));
    assert.throws(() => autoCommand({ ...value, origin: 'http://10.1.2.3/v1/chat/completions' }));
    assert.throws(() => autoCommand({ ...value, reuse: true }));
  }
  assert.doesNotThrow(() => autoCommand(command(local, { slot: 1, action: 'limit', threshold: null, approved: false })));
  assert.doesNotThrow(() => autoCommand(command(lan, { action: 'remove', approved: false })));
  assert.doesNotThrow(() => autoCommand(command(local, { slot: 1, action: 'remove', approved: false })));
  for(const slot of [1,2,3])for(const target of [local,lan,docker])assert.doesNotThrow(()=>autoCommand(command(target,{slot})));
  assert.throws(() => autoCommand(command(lan, { action: 'limit', approved: false })));
});

test('the first computer begins the settings, and brings the program', async (t) => {
  const root = mkdtempSync(join(homedir(), 'muselens-auto-test-'));
  t.after(() => rmSync(root, { recursive: true }));
  const helpers = join(root, 'Helpers');
  mkdirSync(helpers, { mode: 0o700 });
  const engine = join(helpers, 'muselens-engine');
  const archive = randomUUID();
  const says = (home, keep) => {
    writeFileSync(engine, `${SCRIPT}console.log(JSON.stringify(process.argv[4] === 'keep' ? ${JSON.stringify(keep)} : ${JSON.stringify(home)}));\n`);
    chmodSync(engine, 0o700);
  };
  writeFileSync(join(helpers, 'muselens-captions'), 'program');
  const gb = 1024 ** 3;
  const models = [{ name: 'small', bytes: 3 * gb }, { name: 'huge', bytes: 60 * gb }, { name: local.model, bytes: 20 * gb }, { name: 'large', bytes: 30 * gb }];
  says({ archive, ollama: true, models }, { kept: false, why: 'no' });
  assert.deepEqual(await captionHome(root, engine, chosen, 64 * gb), { archive, ollama: true, address: chosen.ollama_address, models: [local.model, 'large', 'small', 'huge'] });
  assert.equal((await captionHome(root, engine, chosen, 16 * gb)).models[0], 'small');
  // Another model is offered first when the owner says so.
  assert.equal((await captionHome(root, engine, { ...chosen, caption_model: 'large' }, 64 * gb)).models[0], 'large');

  const state = {};
  const desk = new CaptionComputers({ storage: { root }, engine, state, changed() {}, chosen: () => chosen }, at(root), () =>
    new CaptionFolder(join(root, 'Captions'), helpers, { ours: NAME, kept: NAME }, () => {}).renew());
  t.after(() => desk.close());
  await desk.execute({ type: 'caption-status' });
  assert.equal(state.captionHome.archive, archive);
  t.mock.method(globalThis, 'fetch', async (url) =>
    Response.json(url.endsWith('/tags') ? { models: [{ name: local.model, digest: 'c'.repeat(64) }] } : { capabilities: ['vision'] }));
  const config = join(root, 'Captions', 'config.json');
  const first = command(local, { slot: 1 });
  // The system did not take the program, so it is as if nothing was asked.
  assert.deepEqual(await desk.execute(first), { ok: false, message: 'captions_setup_failed' });
  assert.equal(existsSync(config), false);
  assert.equal(state.automaticCaptions, undefined);
  says({ archive, ollama: true, models }, { kept: true });
  assert.equal((await desk.execute(first)).ok, true);
  const saved = JSON.parse(readFileSync(config, 'utf8'));
  assert.deepEqual([saved.slots[0].archive, saved.slots[0].model, saved.slots[0].approved, saved.slots[1], saved.threshold], [archive, local.model, null, null, null]);
  assertPrivate(statSync(config));
  assert.equal(readFileSync(join(root, 'Captions', 'muselens-captions'), 'utf8'), 'program');
  assert.equal(state.captionHome, undefined);
  assert.equal(state.automaticCaptions.slots[0].model, local.model);
  // Settings that cannot be read are never begun anew.
  writeFileSync(config, '{', { mode: 0o600 });
  assert.equal((await desk.execute(first)).ok, false);
  assert.equal(readFileSync(config, 'utf8'), '{');
});

test('verified slot changes preserve order, archive, threshold and worker provenance', async (t) => {
  const { root, book, config } = fixture(t);
  const old = readAutomatic(at(root));
  assert.equal(old.threshold, null);
  assert.equal(old.slots.length, 4);
  assert.deepEqual(old.slots.map((s) => s?.origin ?? null), [local.origin, lan.origin, null, null]);
  let vision = true;
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    assert.equal(init.redirect, 'error');
    assert.ok(url.startsWith(docker.origin + '/api/'));
    if (url.endsWith('/show')) assert.deepEqual(JSON.parse(init.body), { model: docker.model });
    return Response.json(url.endsWith('/tags') ? { models: [{ name: docker.model, digest: 'c'.repeat(64) }] } : { capabilities: vision ? ['vision'] : [] });
  });
  const draft = command(docker, { slot: 3 });
  assert.equal((await configureAutomatic(at(root), { ...draft, action: 'test' })).ok, true);
  assert.deepEqual(readAutomatic(at(root)), old);
  vision = false;
  assert.equal((await configureAutomatic(at(root), draft)).ok, false);
  assert.deepEqual(readAutomatic(at(root)), old);
  vision = true;
  assert.equal((await configureAutomatic(at(root), draft)).ok, true);
  const saved = JSON.parse(readFileSync(config, 'utf8'));
  assert.deepEqual(saved.slots.slice(0, 2), book.slots.slice(0, 2));
  assert.equal(saved.slots[2].archive, book.slots[0].archive);
  assert.equal(saved.slots[2].digest, 'c'.repeat(64));
  assert.equal(saved.slots[2].approved, account(docker) + '/' + 'c'.repeat(64));
  assert.equal(saved.slots[3], null);
  assert.equal(saved.threshold, null);
  for (const [target, digest, matches] of [[local, 'a'.repeat(64), true], [docker, 'c'.repeat(64), true], [docker, 'd'.repeat(64), false]]) {
    files.write(join(root, 'Captions', 'worker.json'), { ...target, digest, at: 123, state: 'processing', reason: '#2 connection timed out' });
    assert.equal(readAutomatic(at(root)).worker.matches, matches);
  }
  files.write(join(root, 'Captions', 'speed-3.json'), { route: account(docker) + '/' + 'c'.repeat(64), speed: { count: 2, first: 4000, rest: 3000, at: 123 } });
  assert.equal(readAutomatic(at(root)).slots[2].speed.count, 2);
});

test('offline LAN save retains only its existing approved pin and never claims a new test passed', async (t) => {
  const { root, config } = fixture(t);
  const before = readFileSync(config);
  t.mock.method(globalThis, 'fetch', async () => { throw new TypeError('Synthetic offline endpoint'); });
  const retained = await configureAutomatic(at(root), command());
  assert.equal(retained.ok, true);
  assert.match(retained.message, /unavailable.*identity retained/);
  assert.deepEqual(readFileSync(config), before);
  await assert.rejects(configureAutomatic(at(root), command(lan, { action: 'test' })));
  await assert.rejects(configureAutomatic(at(root), command(docker, { slot: 3 })));
  await assert.rejects(configureAutomatic(at(root), command(lan, { model: 'changed-model' })));
  await assert.rejects(configureAutomatic(at(root), command(local, { slot: 1 })));
  assert.deepEqual(readFileSync(config), before);
});

test('reachable rejection or changed model metadata never becomes an offline save', async (t) => {
  const { root, config } = fixture(t);
  const before = readFileSync(config);
  let mode = 'rejected';
  t.mock.method(globalThis, 'fetch', async (url) => {
    if (mode === 'rejected') return new Response('', { status: 503 });
    if (url.endsWith('/tags')) return Response.json({ models: mode === 'missing' ? [] : [{ name: lan.model, digest: 'c'.repeat(64) }] });
    return Response.json({ capabilities: ['completion'] });
  });
  await assert.rejects(configureAutomatic(at(root), command()));
  for (mode of ['missing', 'not-vision']) {
    assert.equal((await configureAutomatic(at(root), command())).ok, false);
    assert.deepEqual(readFileSync(config), before);
  }
});

test('threshold and clear controls preserve unrelated slots and reject legacy or malformed books', async (t) => {
  const { root, config, book } = fixture(t);
  t.mock.method(globalThis, 'fetch', async () => { throw Error('Controls must not probe'); });
  await configureAutomatic(at(root), command(local, { slot: 1, action: 'limit', threshold: 15, approved: false }));
  assert.equal(readAutomatic(at(root)).threshold, 15);
  await configureAutomatic(at(root), command(local, { slot: 1, action: 'limit', threshold: null, approved: false }));
  await configureAutomatic(at(root), command(lan, { action: 'remove', approved: false }));
  assert.deepEqual(readAutomatic(at(root)).slots.map((s) => s?.origin ?? null), [local.origin, null, null, null]);
  assert.equal(readAutomatic(at(root)).threshold, null);
  for (const bad of [book.slots[1], { ...book, threshold: 0 }, { ...book, slots: [book.slots[0], book.slots[1], book.slots[1], null] }]) {
    files.write(config, bad);
    const bytes = readFileSync(config);
    assert.equal(readAutomatic(at(root)), undefined);
    await assert.rejects(configureAutomatic(at(root), command()));
    assert.deepEqual(readFileSync(config), bytes);
  }
});

test('native hosted sample uses slot four route and authentication without saving', { skip: !process.env.MUSELENS_CAPTION_WORKER }, async (t) => {
  const { createServer } = await import('node:http');
  const { symlinkSync } = await import('node:fs');
  const { root } = fixture(t);
  symlinkSync(process.env.MUSELENS_CAPTION_WORKER, join(root, 'Captions', 'muselens-captions'));
  const before = readAutomatic(at(root));
  const seen = [];
  const server = createServer(async (req, res) => {
    let data = '';
    for await (const part of req) data += part;
    const body = JSON.parse(data);
    seen.push([req.url, body.model, req.headers.authorization === 'Bearer example', req.headers['api-key'] === 'example', body.messages[0].content[1].image_url.url.startsWith('data:image/jpeg;base64,')]);
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ choices: [{ finish_reason: 'stop', message: { content: 'Red and green fruit rests on a table in a shallow bowl. Soft light comes from the left and casts faint shadows across the white surface.' } }] }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => server.close());
  const origin = 'http://127.0.0.1:' + server.address().port + '/v1/chat/completions';
  for (const provider of ['openai', 'open_ai_compatible', 'foundry']) {
    const reply = await configureAutomatic(at(root), command({ provider, model: 'fixture', origin }, { slot: 4, action: 'test', key: provider === 'open_ai_compatible' ? '' : 'example' }));
    assert.ok(reply.ok);
    assert.deepEqual(seen.shift(), ['/v1/chat/completions', 'fixture', provider === 'openai', provider === 'foundry', true]);
    assert.deepEqual(readAutomatic(at(root)), before);
  }
});


test('saved IDs accept either locality and retain archive when first slot is absent',async(t)=>{
 const {root,config,book,slot}=fixture(t);
 const changed={...book,slots:[null,slot(local,'a'.repeat(64)),slot(docker,'c'.repeat(64)),null]};
 files.write(config,changed);
 assert.equal(readAutomatic(at(root)).slots[0],null);
 assert.equal(readAutomatic(at(root)).slots[1].origin,local.origin);
 await configureAutomatic(at(root),command(local,{slot:1,action:'limit',threshold:9,approved:false}));
 assert.equal(readAutomatic(at(root)).threshold,9);
 await configureAutomatic(at(root),command(local,{slot:2,action:'remove',approved:false}));
 assert.equal(readAutomatic(at(root)).slots[1],null);
 await assert.rejects(configureAutomatic(at(root),command(docker,{slot:3,action:'remove',approved:false})));
 assert.equal(readAutomatic(at(root)).slots[2].origin,docker.origin);
});

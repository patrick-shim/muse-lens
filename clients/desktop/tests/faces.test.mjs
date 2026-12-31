// The picture of each profile: the one that the server chose, on every computer the same.
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { FaceFiles } from '../out/test/face-files.mjs';
import { Faces } from '../out/test/faces.mjs';

const HOUR = 60 * 60_000;
const sha = (photo) => photo.toString(16).padStart(64, '0');
const face = (username, photo) => ({ username, photo, sha256: sha(photo) });
const at = (photo) => `app://muselens/photo/face/${sha(photo)}.jpg`;
const folder = (t) => {
  const made = mkdtempSync(join(tmpdir(), 'muselens-test-'));
  t.after(() => rmSync(made, { recursive: true, force: true }));
  return made;
};

/** A server whose choice can be changed, and one computer beside it. */
function computer(t, server = { faces: [face('first', 1), face('second', 2)] }) {
  const it = { server, kept: folder(t), asked: [], changes: 0 };
  it.ask = async ({ path, body }) => {
    it.asked.push(path === '/faces' ? 'faces' : body.photos);
    if (it.server.status !== undefined) return { status: it.server.status, body: null };
    if (path === '/faces') return { status: 200, body: { faces: it.server.faces } };
    if (it.server.drawing === false) return { status: 0, body: null };
    const drawn = body.photos.filter((photo) => photo !== it.server.broken);
    return { status: 200, body: { pictures: drawn.map((photo) => ({ photo, jpeg: Buffer.from(`picture ${photo}`).toString('base64') })) } };
  };
  it.open = () => {
    it.files = new FaceFiles(it.kept);
    it.faces = new Faces(it.files, it.ask, () => (it.changes += 1));
  };
  it.open();
  return it;
}

test('every computer shows the photo that the server chose, whatever it saved itself', async (t) => {
  const [mac, pc] = [computer(t), computer(t)];
  assert.ok((await mac.faces.now()) && (await pc.faces.now()));
  assert.deepEqual(mac.faces.over({ first: 'own', third: 'own' }), { first: at(1), second: at(2), third: 'own' });
  assert.deepEqual(pc.faces.over(), { first: at(1), second: at(2) });
  assert.equal(String(mac.files.read(at(2))), 'picture 2');
  assert.ok(mac.changes > 0);
});

test('a picture is fetched once, a few at a time, and one that nobody needs any more goes', async (t) => {
  const it = computer(t, { faces: Array.from({ length: 20 }, (_, n) => face(`p${n}`, n + 1)) });
  await it.faces.now();
  assert.deepEqual(it.asked.map((one) => (one === 'faces' ? one : one.length)), ['faces', 8, 8, 4]);
  it.asked.length = 0;
  it.server.faces = [face('p0', 1), face('p1', 30)];
  // After the app was started again the pictures are there before the server says anything.
  it.open();
  assert.equal(it.faces.over().p1, at(2));
  await it.faces.now();
  assert.deepEqual(it.asked, ['faces', [30]]);
  assert.deepEqual(it.faces.over(), { p0: at(1), p1: at(30) });
  assert.deepEqual(readdirSync(it.kept).sort(), [`${sha(1)}.jpg`, `${sha(30)}.jpg`, 'faces.json', 'faces.json.last'].sort());
});

test('two profiles may have the same photo', async (t) => {
  const it = computer(t, { faces: [face('first', 1), face('second', 1)] });
  await it.faces.now();
  assert.deepEqual(it.faces.over(), { first: at(1), second: at(1) });
});

test('a picture that did not come leaves the one from before', async (t) => {
  const it = computer(t);
  await it.faces.now();
  it.server = { faces: [face('first', 3), face('second', 4)], broken: 3 };
  assert.equal(await it.faces.now(), true);
  assert.deepEqual(it.faces.over(), { first: at(1), second: at(4) });
  it.server = { faces: [face('first', 5), face('second', 4)], drawing: false };
  assert.equal(await it.faces.now(), false);
  assert.deepEqual(it.faces.over(), { first: at(1), second: at(4) });
});

test('with a server from before this the photos of this computer stand for the profiles', async (t) => {
  for (const status of [404, 0]) {
    const it = computer(t, { status });
    assert.equal(await it.faces.now(), false);
    assert.deepEqual(it.faces.over({ first: 'own' }), { first: 'own' });
    assert.deepEqual(it.asked, ['faces']);
  }
});

test('while the server is away its pictures stay', async (t) => {
  const it = computer(t);
  await it.faces.now();
  it.server = { status: 0 };
  it.open();
  await it.faces.now();
  assert.deepEqual(it.faces.over(), { first: at(1), second: at(2) });
});

test('it is asked once an hour, sooner after no answer, and at once when the server is there again', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_800_000_000_000 });
  const it = computer(t);
  const lists = () => it.asked.filter((one) => one === 'faces').length;
  const look = async (later) => {
    t.mock.timers.tick(later);
    it.faces.look();
    it.faces.look();
    await new Promise((done) => setTimeout(done, 20));
    return lists();
  };
  assert.equal(await look(0), 1);
  assert.equal(await look(HOUR - 1000), 1);
  it.server = { status: 0 };
  assert.equal(await look(1000), 2);
  assert.equal(await look(9 * 60_000), 2);
  assert.equal(await look(60_000), 3);
  it.faces.again();
  assert.equal(await look(0), 4);
});

test('the answer of a server that is no longer the one is not taken', async (t) => {
  const it = computer(t);
  const asked = it.faces.now();
  it.faces.again();
  assert.equal(await asked, false);
  assert.deepEqual(it.faces.over(), {});
});

test('neither the server nor a page reaches another file', async (t) => {
  const it = computer(t, { faces: [{ username: 'first', photo: 1, sha256: '../../elsewhere' }, null, { username: 3 }, face('second', 2)] });
  await it.faces.now();
  assert.deepEqual(it.faces.over(), { second: at(2) });
  writeFileSync(join(it.kept, 'other.jpg'), 'x');
  for (const file of ['other.jpg', 'faces.json', '../x.jpg', '']) assert.equal(it.files.read(`app://muselens/photo/face/${file}`), undefined);
  assert.equal(it.files.read(at(9)), undefined);
  writeFileSync(join(it.kept, 'faces.json'), '{"first":7,"second":"../x"}');
  it.open();
  assert.deepEqual(it.faces.over(), {});
});

test('the screen shows them, and the command says where each is from', async (t) => {
  const it = computer(t);
  let seen = false;
  const known = [['first', 'First'], ['second', 'second'], ['third', 'third'], ['fourth', 'fourth']].map(([username, folder], id) => ({ id: `${id}`, username, folder, status: 'active' }));
  const backend = new EngineBackend({
    seen: () => seen,
    faces: it.files,
    pictures: { faces: () => ({ first: 'own', third: 'own' }), latest: () => [], now: () => undefined },
    ask: async () => ({ status: 200, body: { profiles: known } }),
    askLibrary: async (question) => (question.path.startsWith('/faces') ? it.ask(question) : { status: 404 }),
  });
  t.after(() => backend.close());
  const state = {
    version: '0.00.10', connection: { phase: 'ready', server: 'http://nas.home:8081', bootstrapSelected: true }, profiles: [], selectedProfile: '', mode: 'all',
    recovery: { current: null, saved: [], canSave: false }, run: { phase: 'idle', startedAt: null, progress: null }, preferences: { extensiveTracing: false }, activity: [], browser: { address: '' },
  };
  backend.host = { controller: { state, enrolled: true, busy: false, execute: async () => ({ ok: true, message: '' }) }, setHandsOn() {} };
  backend.publish(state);
  await new Promise((done) => setTimeout(done, 1200));
  assert.deepEqual(it.asked, [], 'nobody looks');
  assert.deepEqual(backend.view().faces, { first: 'own', third: 'own' });
  const { told, faces } = await backend.faces();
  assert.equal(told, true);
  assert.deepEqual(faces.map(({ profile, from }) => [profile, from]), [['first', 'server'], ['second', 'server'], ['third', 'computer'], ['fourth', null]]);
  assert.deepEqual(backend.view().faces, { first: at(1), second: at(2), third: 'own' });
  it.server.faces = [face('first', 6)];
  seen = true;
  backend.publish({ ...state, connection: { ...state.connection, phase: 'error' } });
  backend.publish(state);
  await new Promise((done) => setTimeout(done, 1200));
  assert.equal(backend.view().faces.first, at(6));
});

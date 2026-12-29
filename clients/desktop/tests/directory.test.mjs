import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Directory, search } from '../out/test/directory.mjs';
import { parseProfileRequest } from '../out/test/commands.mjs';
import { ofScripts } from './host/system.mjs';

const { askThrough } = await ofScripts('src/main/server/directory.ts');

const profile = (id, more = {}) => ({
  id, username: `demo_${id}`, folder: `데모 ${id}`, state: 'on', priority: 'normal', version: 1, last_check: null, photos: 0, ...more,
});
/** A server with 250 profiles that counts what it was asked. */
const server = (count = 250) => {
  const all = Array.from({ length: count }, (_, i) => profile(i + 1));
  const asked = [];
  const ask = async (request) => {
    asked.push(request);
    if (request.method !== 'GET') return { status: 200, body: all[0] };
    const from = Number(new URLSearchParams(request.path.slice(1)).get('cursor') ?? 0);
    const to = from + 100;
    return { status: 200, body: { profiles: all.slice(from, to), total: count, next_cursor: to < count ? String(to) : null } };
  };
  return { ask, asked, all };
};

test('all pages are read once and searches are answered from them', async () => {
  const { ask, asked } = server();
  const directory = new Directory(ask, () => {});
  const [first, second] = await Promise.all([
    directory.request({ method: 'GET', path: '' }),
    directory.request({ method: 'GET', path: '?q=demo_24' }),
  ]);
  assert.equal(asked.length, 3);
  assert.deepEqual([first.body.profiles.length, first.body.total, first.body.next_cursor], [100, 250, '100']);
  assert.equal(second.body.total, 11);
  const last = await directory.request({ method: 'GET', path: '?cursor=200' });
  assert.deepEqual([last.body.profiles.length, last.body.next_cursor], [50, null]);
  assert.equal(asked.length, 3);
  assert.equal(directory.profiles.length, 250);
});

test('a search finds names and folders in either way of writing Korean', () => {
  const list = [profile(1, { username: 'Demo_A', folder: '하루' }), profile(2, { folder: null, state: 'paused' })];
  const found = (query) => search(list, new URLSearchParams(query)).profiles.map((p) => p.id);
  assert.deepEqual(found({ q: '@demo_a' }), [1]);
  assert.deepEqual(found({ q: '하루'.normalize('NFD') }), [1]);
  assert.deepEqual(found({ state: 'paused' }), [2]);
});

test('after a change the list is read again, and a reading from before it does not count', async () => {
  const { ask, asked, all } = server(1);
  const heard = [];
  let hold;
  const slow = async (request) => {
    const answer = structuredClone(await ask(request));
    if (request.method === 'GET' && hold) await hold;
    return answer;
  };
  const directory = new Directory(slow, (another) => heard.push(another));
  let release;
  hold = new Promise((done) => (release = done));
  const before = directory.request({ method: 'GET', path: '' });
  await new Promise(setImmediate);
  all[0] = profile(1, { priority: 'highest', version: 2 });
  await directory.request({ method: 'POST', path: '/1/priority', body: { version: 1, priority: 'highest' } });
  assert.deepEqual(heard, [true]);
  release();
  assert.equal((await before).body.profiles[0].priority, 'highest');
  assert.deepEqual(heard, [true, false]);
  assert.equal(asked.filter((r) => r.method === 'GET').length, 2);
});

test('removed profiles are asked from the server', async () => {
  const { ask, asked } = server(1);
  const directory = new Directory(ask, () => {});
  await directory.request({ method: 'GET', path: '?state=archived' });
  assert.equal(asked[0].path, '?state=archived');
  assert.equal(directory.profiles, undefined);
});

test('refusals have a name that the screen has words for', async () => {
  const code = async (status, code, request = { method: 'GET', path: '' }) =>
    (await new Directory(async () => ({ status, body: { code } }), () => {}).request(request)).body?.code;
  assert.equal(await code(404, 'not_found'), 'server_too_old');
  assert.equal(await code(401, 'unauthorized'), 'app_refused');
  assert.equal(await code(401, 'app_not_connected'), 'app_not_connected');
  const post = { method: 'POST', path: '/1/pause', body: { version: 1 } };
  assert.equal(await code(404, 'not_found', post), 'not_found');
  assert.equal(await code(409, 'profile_busy', post), 'profile_busy');
  assert.equal(await code(422, 'invalid_request', post), 'invalid_request');
  // An older server does not know the choice of one photo.
  assert.equal(await code(422, 'invalid_request', { method: 'POST', path: '/1/skipped/retry', body: { posts: ['a'], slide: 1 } }), 'server_too_old');
});

test('skipped posts are asked from the server, and are not the list of profiles', async () => {
  const { ask, asked } = server(1);
  const directory = new Directory(ask, () => {});
  await directory.request({ method: 'GET', path: '/7/skipped' });
  assert.deepEqual(asked.map((r) => r.path), ['/7/skipped']);
  assert.equal(directory.profiles, undefined);
});

test('the screen can ask for nothing but profiles', () => {
  // The engine reads the same list, so what the screen may ask for reaches the server.
  for (const good of JSON.parse(readFileSync(new URL('fixtures/profile-requests.json', import.meta.url), 'utf8')))
    assert.deepEqual(parseProfileRequest(good), good);
  for (const bad of [
    null, [], {}, { method: 'DELETE', path: '/7' }, { method: 'GET', path: '/../agents' }, { method: 'GET', path: '', body: {} },
    { method: 'POST', path: '/7/delete', body: {} }, { method: 'POST', path: '/7/pause' }, { method: 'PUT', path: '', body: {} },
    { method: 'GET', path: '', extra: 1 }, { method: 'GET', path: '/7/skipped/retry' }, { method: 'GET', path: '/7/skipped?cursor=x' }, { method: 'POST', path: '', body: { folder: 'x'.repeat(5000) } },
  ])
    assert.equal(parseProfileRequest(bad), undefined, JSON.stringify(bad)?.slice(0, 80));
});

test('the engine is asked with the connection of this computer', async () => {
  const folder = await mkdtemp(join(tmpdir(), 'directory-'));
  try {
    const engine = join(folder, 'engine.mjs');
    await writeFile(engine, `import { readFileSync, writeFileSync } from 'node:fs';
const folder = ${JSON.stringify(folder)};
writeFileSync(folder + '/flag', process.argv[2]);
writeFileSync(folder + '/asked', readFileSync(0));
console.log('{"status":200,"body":{"id":7}}');
`);
    const request = { method: 'POST', path: '/7/pause', body: { version: 1 } };
    assert.deepEqual(await askThrough(engine, () => '/b')(request), { status: 200, body: { id: 7 } });
    assert.equal((await readFile(join(folder, 'flag'), 'utf8')).trim(), '--profile-request');
    assert.deepEqual(JSON.parse(await readFile(join(folder, 'asked'), 'utf8')), {
      bootstrap: '/b', method: 'POST', path: '/api/v1/profiles/7/pause', body: { version: 1 },
    });
    assert.equal((await askThrough(engine, () => null)(request)).body.code, 'app_not_connected');
    assert.equal((await askThrough(join(folder, 'none'), () => '/b')(request)).body.code, 'engine_silent');
    await writeFile(engine, 'process.exit(1);\n');
    assert.deepEqual(await askThrough(engine, () => '/b')(request), { status: 0, body: { code: 'engine_silent' } });
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
});

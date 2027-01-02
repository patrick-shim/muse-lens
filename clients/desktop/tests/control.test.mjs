import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { connect, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Control, plainView } from '../out/test/control.mjs';
import { hostInto, Log, runInto } from '../out/test/log.mjs';
import { Requests } from '../out/test/requests.mjs';
import { runsSilently } from '../out/test/second-start.mjs';

const folder = (t) => {
  const made = mkdtempSync(join(tmpdir(), 'muselens-test-'));
  t.after(() => rmSync(made, { recursive: true, force: true }));
  return made;
};
/** Collects until it is paused. */
class Pretended {
  #listeners = new Set();
  #state = 'working';
  view = () => ({
    version: '0',
    saved: 1,
    run: { state: this.#state, postsDone: 1 },
    settings: { theme: 'system' },
    history: [],
    directory: [{ username: 'fixture' }],
    faces: { fixture: 'app://muselens/photo/kept/fixture/1.jpg' },
    engine: { photos: { flow: [{ id: '1', src: 'data:image/jpeg;base64,MQ==', stage: 'save' }], latest: [] } },
  });
  async command({ type }) {
    if (type !== 'pause' || this.#state === 'paused') return { ok: false, code: 'nothing_to_do' };
    this.#state = 'paused';
    for (const listener of this.#listeners) listener(this.view());
    return { ok: true };
  }
  profiles = async ({ body }) => ({ status: 201, body });
  subscribe(listener) {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }
}
const lines = (at) => readFileSync(join(at, 'app.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));

async function running(t) {
  const at = folder(t);
  const backend = new Pretended();
  const opened = [];
  const log = new Log(join(at, 'logs'));
  const control = new Control({
    folder: at,
    version: '0',
    requests: new Requests(backend, log),
    view: () => backend.view(),
    trial: (from) => ({ from: from ?? null }),
    dropped: () => ({ photos: [{ post: 'p' }] }),
    computers: async () => backend.computers,
    faces: async () => ({ told: true, faces: [{ profile: 'fixture', folder: 'fixture', from: 'server' }] }),
    subscribe: (listener) => backend.subscribe(listener),
    open: (screen) => opened.push(screen ?? 'window'),
    quit: () => opened.push('quit'),
    window: () => ({ open: opened.at(-1) !== 'away' }),
    putAway: () => opened.push('away'),
  });
  await control.start();
  t.after(() => control.close());
  const { address, token } = JSON.parse(readFileSync(join(at, 'Control', 'control.json'), 'utf8'));
  /** Everything that comes back until the app ends the connection. */
  const say = (text) =>
    new Promise((done, failed) => {
      let heard = '';
      const socket = connect(address, () => socket.write(text));
      socket.setEncoding('utf8').on('data', (more) => (heard += more));
      socket.on('end', () => done(heard.trim()));
      socket.on('error', failed);
    });
  const ask = async (request) => JSON.parse(await say(JSON.stringify({ token, ...request }) + '\n'));
  return { at, backend, control, opened, address, token, say, ask };
}

test('the channel takes what the screen takes, and nothing else', async (t) => {
  const { ask, say, opened, backend, at } = await running(t);
  assert.equal((await ask({ ask: 'view' })).view.run.state, 'working');
  assert.deepEqual(await ask({ ask: 'command', command: { type: 'pause' } }), { ok: true });
  assert.equal(backend.view().run.state, 'paused');
  assert.equal((await ask({ ask: 'command', command: { type: 'pause' } })).code, 'nothing_to_do');
  assert.deepEqual(await ask({ ask: 'dropped' }), { ok: true, photos: [{ post: 'p' }] });
  assert.deepEqual(await ask({ ask: 'faces' }), { ok: true, told: true, faces: [{ profile: 'fixture', folder: 'fixture', from: 'server' }] });
  // A server from before this tells nothing of its computers.
  const none = await ask({ ask: 'computers' });
  assert.deepEqual([none.ok, none.code], [false, 'no_computers']);
  backend.computers = [{ id: 'a', name: 'Mac', own: true, state: 'idle', words: '', face: 'app://muselens/photo/kept/a/1.jpg' }];
  assert.deepEqual(await ask({ ask: 'computers' }), { ok: true, computers: [{ id: 'a', name: 'Mac', own: true, state: 'idle', words: '' }] });
  assert.deepEqual(await ask({ ask: 'trial' }), { ok: true, from: null });
  assert.deepEqual(await ask({ ask: 'trial', from: 0.2 }), { ok: true, from: 0.2 });
  for (const from of [0, 1.1, '0.2', null]) assert.equal((await ask({ ask: 'trial', from })).code, 'unknown_request');
  const added = await ask({
    ask: 'profiles',
    request: { method: 'POST', path: '', body: { username: 'demo_cli', folder: '새 폴더' } },
  });
  assert.equal(added.answer.status, 201);
  assert.deepEqual(await ask({ ask: 'open', screen: 'settings' }), { ok: true });
  assert.deepEqual(opened, ['settings']);
  for (const wrong of [
    { ask: 'command', command: { type: 'no-limits' } },
    { ask: 'command', command: { type: 'pause', hurry: true } },
    { ask: 'profiles', request: { method: 'DELETE', path: '/1' } },
    { ask: 'open', screen: 'elsewhere' },
    { ask: 'everything' },
  ])
    assert.equal((await ask(wrong)).code, 'unknown_request', JSON.stringify(wrong));
  for (const text of ['nonsense\n', '{"ask":"view"}\n', '{"ask":"view","token":"00"}\n', 'null\n', 'x'.repeat(70_000)])
    assert.equal(JSON.parse(await say(text)).code, 'unknown_request');
  const written = lines(join(at, 'logs')).map(({ level, fields }) => [level, fields.source, fields.request, fields.result]);
  assert.ok(written.some((line) => line.join() === 'WARN,cli,no-limits,unknown_request'));
  assert.deepEqual(
    written.filter((line) => line[3] !== 'unknown_request'),
    [
      ['INFO', 'cli', 'pause', 'done'],
      ['WARN', 'cli', 'pause', 'nothing_to_do'],
      ['INFO', 'cli', 'profile-add', 201],
    ],
  );
});

test('a second start leaves an app alone that is there but does not answer', async (t) => {
  assert.equal(await runsSilently(folder(t)), false, 'nothing runs');
  const { at } = await running(t);
  assert.equal(await runsSilently(at), false, 'it answers');
  const busy = folder(t);
  const address = process.platform === 'win32' ? `\\\\.\\pipe\\muselens-test-${process.pid}` : join(busy, 'app.sock');
  const server = createServer((socket) => socket.on('error', () => {}).resume());
  await new Promise((done) => server.listen(address, done));
  mkdirSync(join(busy, 'Control'));
  writeFileSync(join(busy, 'Control', 'control.json'), JSON.stringify({ address, token: 'x' }));
  assert.equal(await runsSilently(busy, 200), true);
  server.close();
  await new Promise((done) => setTimeout(done, 50));
  assert.equal(await runsSilently(busy, 200), false, 'it was killed and left its file');
});

test('watching tells every change until the reader leaves', async (t) => {
  const { address, token, backend } = await running(t);
  const socket = connect(address, () => socket.write(JSON.stringify({ token, ask: 'watch' }) + '\n'));
  const states = [];
  let rest = '';
  const until = (count) =>
    new Promise((done) => {
      const read = (more) => {
        const parts = (rest + more).split('\n');
        rest = parts.pop();
        for (const part of parts) states.push(JSON.parse(part).view.run.state);
        if (states.length < count) return;
        socket.off('data', read);
        done();
      };
      socket.on('data', read);
    });
  socket.setEncoding('utf8');
  const first = until(1);
  await first;
  const second = until(2);
  await backend.command({ type: 'pause' });
  await second;
  assert.deepEqual([states[0], states.at(-1)], ['working', 'paused']);
  socket.destroy();
});

test('only the owner can reach it, and it leaves nothing behind', { skip: process.platform === 'win32' }, async (t) => {
  const { at, control } = await running(t);
  assert.equal(statSync(join(at, 'Control')).mode & 0o777, 0o700);
  assert.equal(statSync(join(at, 'Control', 'control.json')).mode & 0o777, 0o600);
  control.close();
  assert.deepEqual(readdirSync(join(at, 'Control')), []);
});

test('pictures and the list of profiles are not in the plain view', () => {
  const backend = new Pretended();
  const text = plainView(backend.view());
  assert.ok(!text.includes('data:') && !text.includes('app:') && !text.includes('directory'));
});

test('a code or the address of a caption computer is never written down', async (t) => {
  const at = folder(t);
  const said = { ok: false, code: 'refused', message: 'words' };
  const requests = new Requests({ command: async () => said, profiles: async () => ({ status: 0 }) }, new Log(at));
  await requests.command({ type: 'enroll', code: 'igenroll1.secret', computer: 'mac' }, 'cli');
  await requests.command({ type: 'caption-save', slot: 0, address: 'http://user:secret@pc:1', model: 'm' }, 'screen');
  assert.equal((await requests.command({ type: 'retry' }, 'menu')).message, 'words');
  assert.ok(!readFileSync(join(at, 'app.jsonl'), 'utf8').includes('secret'));
  assert.deepEqual(lines(at).map((line) => line.fields.result), ['refused', 'refused', 'refused']);
});

test('a request that nothing knows or that breaks is not passed over in silence', async (t) => {
  t.mock.method(console, 'error', () => {});
  const at = folder(t);
  const command = async ({ type }) => { if (type === 'collect') throw new Error('broken'); return { ok: type === 'pause', code: 'refused', message: 'words' }; };
  const requests = new Requests({ command, profiles: async () => ({ status: 0 }) }, new Log(at));
  const well = [];
  for (const value of [{ type: 'pause' }, { type: 'stop' }, { type: 'collect' }, { type: 'forgotten', secret: 'x' }, { type: 'http://secret' }, null]) well.push(await requests.screen(value));
  assert.deepEqual(well, [true, true, false, false, false, false]);
  assert.deepEqual(lines(at).slice(3).map(({ fields }) => [fields.request, fields.result]), [['forgotten', 'unknown_request'], ['?', 'unknown_request'], ['?', 'unknown_request']]);
  assert.ok(!readFileSync(join(at, 'app.jsonl'), 'utf8').includes('secret'));
});

test('the log stays within its bounds and forgets what is old', (t) => {
  const at = folder(t);
  writeFileSync(join(at, 'app.9.jsonl'), 'old\n');
  utimesSync(join(at, 'app.9.jsonl'), 1, 1);
  const log = new Log(at, 300);
  for (let n = 0; n < 100; n++) log.write('INFO', { code: 'test', n });
  const files = readdirSync(at).sort();
  assert.equal(files.length, 10);
  for (const file of files) assert.ok(statSync(join(at, file)).size <= 300, file);
  assert.equal(lines(at).at(-1).fields.n, 99);
});

test('a log that could not be written for a while says how much of it is missing', (t) => {
  const at = join(folder(t), 'logs');
  const log = new Log(at);
  // A file stands where its folder belongs.
  writeFileSync(at, '');
  for (let n = 0; n < 3; n++) log.write('INFO', { code: 'test', n });
  rmSync(at);
  for (let n = 3; n < 5; n++) log.write('INFO', { code: 'test', n });
  assert.deepEqual(lines(at).map(({ fields }) => fields.n ?? [fields.code, fields.lines]), [['log_lines_lost', 3], 3, 4]);
});

test('details that the central log has are here only before an error, and all while it is cut off', (t) => {
  const at = folder(t);
  const log = new Log(at);
  let has = true;
  log.elsewhere = () => has;
  const codes = () => lines(at).map(({ fields }) => fields.n ?? fields.code);
  log.write('INFO', { code: 'app_started' });
  for (let n = 0; n < 250; n++) log.write('INFO', { code: 'request', n });
  log.write('WARN', { code: 'request', result: 'refused' });
  assert.deepEqual(codes(), ['app_started', 'request']);
  log.write('ERROR', { code: 'error' });
  assert.deepEqual(codes(), ['app_started', 'request', ...Array.from({ length: 200 }, (_, n) => n + 50), 'error']);
  const times = lines(at).map(({ timestamp }) => timestamp);
  assert.ok(times[2] <= times.at(-1));
  log.write('INFO', { code: 'request', n: 'last' });
  assert.equal(codes().at(-1), 'error');
  has = false;
  log.write('INFO', { code: 'request', n: 'cut' });
  assert.deepEqual(codes().slice(-3), ['error', 'last', 'cut']);
  has = true;
  log.write('INFO', { code: 'request', n: 'there again' });
  assert.equal(codes().at(-1), 'cut');
});

test('each activity is written once, and the collection only when it changed', (t) => {
  const at = folder(t);
  const log = new Log(at);
  const activity = hostInto(log);
  const line = (id, level = 'info') => ({ id, at: '', level, message: `m${id}` });
  const run = (phase, message = '') => ({ phase, message });
  activity({ activity: [line(1)], run: run('working') });
  activity({ activity: [line(1), line(2, 'error')], run: run('failed', 'why') });
  activity({ activity: [], run: run('failed', 'why') });
  const backend = new Pretended();
  const note = runInto(log);
  note(backend.view());
  note(backend.view());
  backend.command({ type: 'pause' });
  note(backend.view());
  assert.deepEqual(
    lines(at).map(({ level, fields }) => [level, fields.code, fields.message ?? fields.state]),
    [
      ['INFO', 'activity', 'm1'],
      ['ERROR', 'activity', 'm2'],
      ['WARN', 'run_ended', 'why'],
      ['INFO', 'run_changed', 'working'],
      ['INFO', 'run_changed', 'paused'],
    ],
  );
});

test('a rest and a pause are no warnings in the log', (t) => {
  const at = folder(t);
  const log = new Log(at);
  const activity = hostInto(log);
  for (const run of [
    { phase: 'paused', message: 'by the owner' }, { phase: 'paused', message: 'a', situation: 'updating' },
    { phase: 'needs_attention', message: 'b', situation: 'pace_day' }, { phase: 'needs_attention', message: 'c', situation: 'sign_in' }, { phase: 'failed', message: 'd' },
  ]) activity({ activity: [], run });
  const note = runInto(log);
  const view = (state, situation) => ({ saved: 0, run: { state, postsDone: 1, situation }, engine: { photos: {} } });
  for (const now of [view('waiting', 'rest'), view('waiting', 'too_many_requests'), view('needs_you', 'sign_in')]) note(now);
  assert.deepEqual(lines(at).map(({ level }) => level), ['INFO', 'INFO', 'INFO', 'WARN', 'WARN', 'INFO', 'WARN', 'WARN']);
});

test('a profile that went to the end of its set is written once, with what it left', (t) => {
  const at = folder(t);
  const note = runInto(new Log(at));
  const view = (later, postsDone = 1) => ({ saved: 0, run: { state: 'working', postsDone }, engine: { photos: {}, chosen: { left: ['demo_b', 'demo_c', 'demo_a'], ...(later ? { later } : {}) } } });
  const went = { name: 'demo_a', posts: 50, left: 120 };
  for (const now of [view(), view(went), view(went, 2), view(), view(went)]) note(now);
  assert.deepEqual(
    lines(at).filter(({ fields }) => fields.code === 'profile_to_the_end').map(({ level, fields }) => [level, fields.profile, fields.posts, fields.posts_left, fields.profiles_left]),
    [['INFO', 'demo_a', 50, 120, 3], ['INFO', 'demo_a', 50, 120, 3]],
  );
});

test('what a run says has the number of its job, and another run begins without one', (t) => {
  const at = folder(t);
  const log = new Log(at);
  const activity = hostInto(log);
  const told = (id, phase) => activity({ activity: [{ id, at: '', level: 'info', message: `m${id}` }], run: { phase, message: '' } });
  told(1, 'starting');
  log.job = 'one';
  told(2, 'working');
  told(3, 'completed');
  told(4, 'completed');
  told(5, 'starting');
  assert.deepEqual(
    lines(at).map(({ fields }) => [fields.message || fields.code, fields.trace_id]),
    [['m1', undefined], ['m2', 'one'], ['m3', 'one'], ['run_ended', 'one'], ['m4', undefined], ['m5', undefined]],
  );
});

test('changing the account needs the word of the owner, which no page can give', async (t) => {
  const { ask, backend } = await running(t);
  const seen = [];
  backend.command = async (command) => (seen.push(command), { ok: true });
  const command = { type: 'switch-account' };
  assert.equal((await ask({ ask: 'command', command })).code, 'confirmation_needed');
  assert.equal((await ask({ ask: 'command', command: { ...command, confirmed: true } })).code, 'unknown_request');
  assert.equal(seen.length, 0);
  assert.equal((await ask({ ask: 'command', command, confirmed: true })).ok, true);
  assert.deepEqual(seen, [{ ...command, confirmed: true }]);
});

test('a quiet log begins a new file after some days', (t) => {
  const at = folder(t);
  const old = (days) => JSON.stringify({ timestamp: new Date(Date.now() - days * 86_400_000).toISOString(), level: 'INFO', fields: { code: 'old' } }) + '\n';
  for (const [days, files] of [[2, 1], [4, 2]]) {
    writeFileSync(join(at, 'app.jsonl'), old(days));
    new Log(at).write('INFO', { code: 'new' });
    assert.equal(readdirSync(at).length, files);
  }
});

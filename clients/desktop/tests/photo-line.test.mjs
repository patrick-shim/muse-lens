import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { parseCommand } from '../out/test/commands.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { compare, keeping, stopAt, stops } from '../out/test/line.mjs';
import { ofScripts } from './host/system.mjs';

const { PhotoTrial } = await ofScripts('src/main/photo-trial.ts');

// Scores as the detector gives them: single precision, highest first.
const f = Math.fround;
const invented = [0.91, 0.6, 0.4, 0.399, 0.25, 0.2501, 0.02, 0.005, 0].map(f).sort((a, b) => b - a).map((score) => ({ src: `${score}`, score }));

test('the line has a place between every two photos, from certain ones to the lowest', () => {
  const all = stops(invented, 0.4);
  assert.deepEqual(all, [{ lower: 0.4, kept: 3 }, { lower: 0.399, kept: 4 }, { lower: 0.25, kept: 6 }, { lower: 0.02, kept: 7 }]);
  assert.deepEqual([0.4, 0.3, 0.25, 0.01].map((lower) => stopAt(all, lower)), [0, 1, 2, 3]);
  assert.deepEqual(stops([], 0.4), [{ lower: 0.4, kept: 0 }]);
  // The present line has a place of its own, so the handle can always leave it.
  assert.deepEqual(stops(invented, 0.4, 0.3)[2], { lower: 0.3, kept: 4 });
  assert.deepEqual(stops(invented, 0.4, 0.012).at(-1), { lower: 0.012, kept: 7 });
});

test('the line never leaves out the photo it was taken from', () => {
  for (let n = 10; n <= 400; n += 1)
    for (const score of [f(n / 1000), f(n / 1000 - 1e-6), f(n / 1000 + 4e-4)]) {
      const lower = keeping(score, 0.4);
      assert.ok(score < f(0.01) || f(lower) <= score, `${score} ${lower}`);
      assert.ok(score - lower < 0.0011 || score > 0.4, `${score} ${lower}`);
    }
  assert.deepEqual([keeping(f(0.9), 0.4), keeping(0, 0.4)], [0.4, 0.01]);
});

test('another line is told beside the present one', () => {
  assert.deepEqual(compare(invented, 0.4, 0.25), { all: 9, now: 3, next: 6, added: 3, dropped: 0 });
  assert.deepEqual(compare(invented, 0.25, 0.4), { all: 9, now: 6, next: 3, added: 0, dropped: 3 });
});

test('only a line for doubtful photos can be asked for', () => {
  assert.deepEqual(parseCommand({ type: 'photo-choice', choice: 'any_trace', from: 0.2 }), { type: 'photo-choice', choice: 'any_trace', from: 0.2 });
  assert.deepEqual(parseCommand({ type: 'photo-trial', count: 3000 }), { type: 'photo-trial', count: 3000 });
  for (const wrong of [{ type: 'photo-choice', choice: 'person', from: 0.2 }, { type: 'photo-choice', choice: 'any_trace', from: 1.1 }, { type: 'photo-trial', count: 3001 }, { type: 'photo-trial', count: 1.5 }, { type: 'photo-trial' }])
    assert.equal(parseCommand(wrong), undefined);
});

/** A trial with an engine that is a small script. */
function trialOf(t, script) {
  const home = mkdtempSync(join(tmpdir(), 'trial-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const engine = join(home, 'engine.mjs');
  writeFileSync(engine, `import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
const home = ${JSON.stringify(home)};
const tell = (...lines) => lines.forEach((line) => process.stdout.write(JSON.stringify(line) + '\\n'));
writeFileSync(home + '/asked', readFileSync(0));
${script}`);
  const folder = join(home, 'pictures');
  mkdirSync(folder);
  writeFileSync(join(folder, '1.jpg'), 'left by a crash');
  const ends = [];
  const trial = new PhotoTrial({ engine, processor: '/p', resources: '/r', folder, enrolled: () => '/b', ended: ({ elapsed_ms, ...facts }) => ends.push(facts) });
  assert.ok(!existsSync(folder), 'pictures of the owner do not stay');
  const until = async (is) => {
    for (let i = 0; !is(); i++) {
      assert.ok(i < 500, 'it takes too long');
      await new Promise((done) => setTimeout(done, 10));
    }
  };
  return { home, folder, trial, ends, until };
}

test('photos of the server are shown by how sure the detector is', async (t) => {
  const { home, folder, trial, ends, until } = trialOf(
    t,
    `mkdirSync(home + '/pictures');
writeFileSync(home + '/pictures/7.jpg', 'small');
tell({ type: 'found', all: 4 }, { type: 'photo', id: 7, score: 0.2, file: '7.jpg' }, { type: 'photo', id: 8, score: 0.9, file: '8.jpg' },
  { type: 'skipped', id: 9 }, { type: 'photo', id: 10, score: 0.35, file: '10.jpg' }, { type: 'end', why: null });`,
  );
  const backend = new EngineBackend({
    trial,
    judged: { dropped: [{ src: 'app://muselens/judged/x.jpg', score: 0.1 }], view: () => ({ examples: [], judged: { all: 0, any_trace: 0, person: 0 } }) },
    askLibrary: async ({ path }) => (path === '/captions' ? { status: 404 } : { status: 200, body: { choice: 'any_trace', any_trace_from: 0.291, person_from: 0.4 } }),
  });
  t.after(() => backend.close());
  const state = {
    connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' }, profiles: [], selectedProfile: '', mode: 'one',
    recovery: { current: null, saved: [], canSave: false }, preferences: { theme: 'system' }, activity: [], browser: { address: '' }, run: { phase: 'idle', startedAt: null, progress: null, message: '' },
  };
  backend.host = { setHandsOn() {}, controller: { busy: false, enrolled: null, state } };
  backend.publish(state);
  await until(() => backend.view().choice);
  assert.equal((await backend.command({ type: 'photo-trial', count: 4 })).code, 'not_connected');
  backend.host.controller.enrolled = '/b';
  assert.deepEqual(await backend.command({ type: 'photo-trial', count: 4 }), { ok: true });
  assert.equal((await backend.command({ type: 'photo-trial', count: 4 })).code, 'nothing_to_do', 'one at a time');
  await until(() => backend.view().trial.state === 'ended');
  assert.deepEqual(JSON.parse(readFileSync(join(home, 'asked'), 'utf8')), { bootstrap: '/b', count: 4, processor: '/p', resources: '/r', folder });
  assert.deepEqual(backend.view().trial, { state: 'ended', all: 4, judged: 3, skipped: 1 });
  assert.deepEqual(ends, [{ photos: 4, judged: 3, skipped: 1, result: 'done' }]);
  assert.deepEqual(backend.trial().map((p) => p.score), [0.9, 0.35, 0.2, 0.1]);
  const { counts, photos } = backend.trialInNumbers(0.15);
  assert.deepEqual(counts, { all: 4, now: 2, next: 3, added: 1, dropped: 0 });
  assert.deepEqual(photos.map((p) => p.photo), [8, 10, 7, null]);
  const seven = backend.trial()[2].src;
  assert.equal(String(trial.read(seven)), 'small');
  for (const other of [seven.replace('/1/', '/2/'), 'app://muselens/trial/1/../asked', 'app://muselens/trial/1/8.jpg/']) assert.equal(trial.read(other), undefined);
  assert.equal((await backend.command({ type: 'photo-trial-stop' })).code, 'nothing_to_do');
});

test('a trial tells why it ended, and the owner can end it', async (t) => {
  const away = trialOf(t, `tell({ type: 'end', why: 'storage_away' });`);
  away.trial.start(5);
  await away.until(() => away.trial.view.state === 'ended');
  assert.deepEqual([away.trial.view.why, away.ends[0].result], ['storage_away', 'storage_away']);

  const broken = trialOf(t, `tell({ type: 'found', all: 4 }); process.stdout.write('{"type":"pho'); process.exitCode = 3;`);
  broken.trial.start(5);
  await broken.until(() => broken.trial.view.state === 'ended');
  assert.equal(broken.trial.view.why, 'failed');

  const long = trialOf(t, `tell({ type: 'found', all: 4 }, { type: 'photo', id: 7, score: 0.2, file: '7.jpg' }); setTimeout(() => {}, 30_000);`);
  long.trial.start(5);
  await long.until(() => long.trial.photos.length === 1);
  assert.equal(long.trial.stop(), true);
  await long.until(() => long.trial.view.state === 'ended');
  assert.deepEqual([long.trial.view.why, long.trial.view.stopped, long.trial.photos.length, long.ends[0].result], [undefined, true, 1, 'stopped']);
  long.trial.start(5);
  await long.until(() => long.trial.photos.length === 1);
  long.trial.close();
  assert.deepEqual([long.ends[1].result, existsSync(long.folder)], ['closed', false]);
});

test('a trial that began before the server answered is told, too', async (t) => {
  const { trial, until } = trialOf(t, `tell({ type: 'end', why: 'server_too_old' });`);
  const backend = new EngineBackend({ trial });
  t.after(() => backend.close());
  const state = {
    connection: { phase: 'ready', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' }, profiles: [], selectedProfile: '', mode: 'one',
    recovery: { current: null, saved: [], canSave: false }, preferences: { theme: 'system' }, activity: [], browser: { address: '' }, run: { phase: 'idle', startedAt: null, progress: null, message: '' },
  };
  backend.host = { setHandsOn() {}, controller: { busy: false, enrolled: '/b', state } };
  backend.publish(state);
  await backend.command({ type: 'photo-trial', count: 4 });
  await until(() => backend.view().trial?.state === 'ended');
  assert.deepEqual([backend.view().choice, backend.view().trial.why], [undefined, 'server_too_old']);
  assert.equal(backend.trialInNumbers().trial.why, 'server_too_old');
});

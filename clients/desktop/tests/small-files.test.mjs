import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { ofScripts } from './host/system.mjs';

const { Own } = await ofScripts('src/main/base/own.ts');
const { writeSmall, writeWaiting } = await ofScripts('src/main/base/small-file.ts');
const { AppSettings } = await ofScripts('src/main/server/app-settings.ts');
const { Collections } = await ofScripts('src/main/photos/collections.ts');

function folder(t) {
  const at = mkdtempSync(join(tmpdir(), 'small-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  return at;
}
function quiet(t) {
  const said = [];
  t.mock.method(console, 'error', (...what) => said.push(what.join(' ')));
  return said;
}

test('a file that was cut off costs only the last change', (t) => {
  const said = quiet(t);
  const file = join(folder(t), 'app-settings.json');
  const own = new Own(file);
  own.change({ names: { 'http://a': 'Mac' } });
  own.change({ working: true });
  // A power cut or a bad disk: every length of the file that can remain.
  const whole = readFileSync(file, 'utf8');
  const last = readFileSync(`${file}.last`, 'utf8');
  for (let length = 0; length < whole.length; length += 1) {
    writeFileSync(file, whole.slice(0, length));
    writeFileSync(`${file}.last`, last);
    assert.deepEqual(new Own(file).state, { working: false, names: { 'http://a': 'Mac' } }, `${length}`);
    assert.equal(readFileSync(`${file}.broken${length ? `-${Math.min(length + 1, 9)}` : ''}`, 'utf8'), whole.slice(0, length));
  }
  // Those that were put aside first are never written over, and they do not fill the disk.
  for (let length = 0; length < 8; length += 1) assert.equal(readFileSync(`${file}.broken${length ? `-${length + 1}` : ''}`, 'utf8'), whole.slice(0, length));
  assert.equal(readdirSync(dirname(file)).filter((name) => name.includes('.broken')).length, 9);
  assert.equal(said.length, whole.length);
});

test('with both files broken the app starts as new, and writes again', (t) => {
  quiet(t);
  const file = join(folder(t), 'app-settings.json');
  writeFileSync(file, '\0\0\0\0');
  writeFileSync(`${file}.last`, '[]');
  const own = new Own(file);
  assert.equal(own.state.working, false);
  own.change({ working: true });
  assert.equal(new Own(file).state.working, true);
});

test('the power goes between the two names', (t) => {
  const file = join(folder(t), 'app-settings.json');
  new Own(file).change({ working: true });
  writeFileSync(`${file}.last`, readFileSync(file));
  rmSync(file);
  assert.equal(new Own(file).state.working, true);
});

test('no file is no error', (t) => {
  const said = quiet(t);
  const at = folder(t);
  assert.equal(new Own(join(at, 'app-settings.json')).state.working, false);
  assert.deepEqual([said, readdirSync(at)], [[], []]);
});

test('what has another shape falls back one by one', (t) => {
  const file = join(folder(t), 'app-settings.json');
  writeFileSync(file, JSON.stringify({ working: true, names: { 'http://a': 'Mac', 'http://b': 3 } }));
  assert.deepEqual(new Own(file).state, { working: true, names: { 'http://a': 'Mac' } });
  writeFileSync(file, JSON.stringify({ names: [1] }));
  assert.deepEqual(new Own(file).state.names, {});
});

test('one bad collection costs only itself', (t) => {
  const file = join(folder(t), 'collections.json');
  const photo = { sha256: 'a'.repeat(64), id: 'one', slide: 1 };
  const good = { at: 5, elapsed: 7, counts: { downloaded: 3, saved: 2, checked: 2, compared: 2 }, pace: { ms: 9, posts: 1 }, steps: { one: 'sent' }, waiting: [photo], choice: 'person' };
  for (const bad of [null, 1, 'x', [], { counts: null }, { counts: { saved: 'many' }, waiting: 5, steps: null, pace: [], finished: {}, reached: 1 }, { waiting: [null, {}] }]) {
    writeFileSync(file, JSON.stringify({ collections: { bad, good }, profiles: { bad, good: { of: 'good', at: 5, saved: 2 } } }));
    const kept = new Collections(file);
    const one = kept.of('good');
    assert.deepEqual([one.elapsed, one.counts.saved, one.pace, one.waiting, one.choice, one.steps], [7, 2, { ms: 9, posts: 1 }, [photo], 'person', { one: 'sent' }]);
    assert.deepEqual(kept.last('good'), { at: 5, saved: 2 });
    const other = kept.of('bad');
    assert.deepEqual([other.counts.saved, other.pace.ms, other.waiting, other.steps], [0, 0, [], {}], JSON.stringify(bad));
    kept.saved('good', 'good', 6);
    kept.rename('bad', 'good');
    kept.write();
    assert.deepEqual(new Collections(file).last('good'), { at: 6, saved: 3 });
  }
  for (const text of ['{"collections":null}', '{"collections":[1],"profiles":7}', 'null', '7']) {
    quiet(t);
    writeFileSync(file, text);
    rmSync(`${file}.last`, { force: true });
    assert.equal(new Collections(file).of('new').counts.saved, 0, text);
    t.mock.restoreAll();
  }
});

test('only the files with a meaning remain', (t) => {
  const at = folder(t);
  const own = new Own(join(at, 'app-settings.json'));
  own.change({ working: true });
  own.change({ working: false });
  assert.deepEqual(readdirSync(at).sort(), ['app-settings.json', 'app-settings.json.last']);
  assert.ok(!existsSync(join(at, 'app-settings.json.next')));
});

// A folder in the way stands for a file that another program holds: nothing can take its name.
function held(file) {
  mkdirSync(join(file, 'held'), { recursive: true });
  return () => rmSync(file, { recursive: true });
}

test('what another program held up is written a moment later, the newest only', async (t) => {
  const said = quiet(t);
  const file = join(folder(t), 'app-settings.json');
  const free = held(`${file}.next`);
  // Many saves in a moment are not many tries, so it is not given up for longer.
  for (let step = 0; step < 20; step += 1) writeSmall(file, { step });
  assert.ok(!existsSync(file));
  free();
  for (let i = 0; i < 100 && !existsSync(file); i += 1) await new Promise((done) => setTimeout(done, 20));
  assert.deepEqual(JSON.parse(readFileSync(file, 'utf8')), { step: 19 });
  await new Promise((done) => setTimeout(done, 300));
  assert.ok(!existsSync(`${file}.last`), 'written once');
  assert.deepEqual(said, []);
});

test('the app ends with what it still had to write, or says that it could not', (t) => {
  const said = quiet(t);
  const at = folder(t);
  const [open, shut] = [join(at, 'open.json'), join(at, 'shut.json')];
  const free = held(`${open}.next`);
  held(`${shut}.next`);
  writeSmall(open, { step: 1 });
  writeSmall(shut, { step: 1 });
  free();
  const from = Date.now();
  writeWaiting();
  assert.ok(Date.now() - from < 2000);
  assert.deepEqual(JSON.parse(readFileSync(open, 'utf8')), { step: 1 });
  assert.equal(said.length, 1);
  assert.match(said[0], /Not written, and the app ends: .*shut\.json/);
});

test('what could not be read is told once, with what the app started from', (t) => {
  quiet(t);
  const at = folder(t);
  const told = [];
  const tell = (instead, aside) => told.push([instead, aside]);
  const file = join(at, 'settings.json');
  new AppSettings(file).change('theme', 'dark');
  new AppSettings(file).change('theme', 'light');
  new AppSettings(file, undefined, undefined, tell);
  assert.deepEqual(told, []);
  writeFileSync(file, '{');
  assert.equal(new AppSettings(file, undefined, undefined, tell).values.theme, 'dark');
  assert.deepEqual(told.splice(0), [['before', 'settings.json.broken']]);
  // Nothing is left: the default counts until the server tells, and not what an old version kept.
  writeFileSync(file, '{');
  writeFileSync(`${file}.last`, '');
  const settings = new AppSettings(file, undefined, () => ({ theme: 'dark' }), tell);
  assert.equal(settings.values.theme, 'system');
  assert.deepEqual(told.splice(0), [['lost', 'settings.json.broken-2']]);
  assert.equal(new AppSettings(file, undefined, () => ({ theme: 'dark' }), tell).values.theme, 'system');
  assert.deepEqual(told, []);
});

test('the owner is told of each file until it was seen', (t) => {
  const file = join(folder(t), 'app-settings.json');
  const own = new Own(file);
  own.unreadable([]);
  assert.equal(existsSync(file), false);
  own.unreadable([{ name: 'settings_before', at: 1 }, { name: 'work_lost', at: 1 }]);
  own.unreadable([{ name: 'settings_lost', at: 2, aside: 'settings.json.broken' }]);
  const kept = [{ name: 'work_lost', at: 1 }, { name: 'settings_lost', at: 2, aside: 'settings.json.broken' }];
  assert.deepEqual(new Own(file).state.unread, kept);
  own.change({ unread: undefined });
  assert.equal(new Own(file).state.unread, undefined);
  // One that this version has no words for is left out.
  writeFileSync(file, JSON.stringify({ unread: [{ name: 'toString', at: 1 }, 'x'] }));
  assert.equal(new Own(file).state.unread, undefined);
});

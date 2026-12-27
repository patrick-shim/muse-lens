import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ofScripts, SCRIPT } from './host/system.mjs';

const { Updater } = await ofScripts('src/main/updater.ts');


const until = async (probe) => {
  for (const end = Date.now() + 10_000; Date.now() < end; await new Promise((done) => setTimeout(done, 20)))
    if (probe()) return;
  throw new Error('Not reached');
};

/** An app whose engine is a small script. */
function app(t, { ready = true, stays = false, before = '', ...more } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'muselens-updater-'));
  const engine = join(home, 'engine');
  const answer = JSON.stringify(ready ? { state: 'ready', build: 161, version: '0.00.12', notes: ['빨라짐'] } : { state: 'none' });
  writeFileSync(
    engine,
    `${SCRIPT}const { appendFileSync } = require('node:fs');
const words = process.argv.slice(2);
// Windows removes no folder that a program works in.
process.chdir(require('node:os').tmpdir());
const note = (line) => appendFileSync(${JSON.stringify(join(home, 'calls'))}, line + '\\n');
note(words.join(' '));
if (words[0] === 'update-look') {
  const before = ${JSON.stringify(before)};
  if (before) console.log(before);
  setTimeout(() => console.log(${JSON.stringify(answer)}), before ? 500 : 0);
} else if (${stays}) process.exitCode = 1;
else {
  console.log('waiting');
  process.stdin.on('error', () => {}).on('close', () => note('ended')).resume();
}
`,
  );
  const at = { work: 'none', inUse: false, visible: false, now: Date.parse('2027-01-01'), quits: 0, asked: 0, told: [], ...more };
  const data = join(home, 'data');
  const folder = `${data}-updates`;
  mkdirSync(folder);
  const updater = new Updater({
    engine, app: '/Applications/MuseLens.app', data, build: 160,
    enrolled: () => at.enrolled ?? '/connection.json',
    work: () => at.work,
    makeWay: () => at.asked++,
    inUse: () => at.inUse,
    visible: () => at.visible,
    asks: (version) => at.told.push(version),
    quit: () => at.quits++,
    changed: () => {},
    now: () => at.now,
  });
  t.after(() => {
    updater.close();
    rmSync(home, { recursive: true, force: true });
  });
  const calls = () => (existsSync(join(home, 'calls')) ? readFileSync(join(home, 'calls'), 'utf8').trim().split('\n') : []);
  return { at, updater, folder, calls, data, note: (name, value) => writeFileSync(join(folder, name), JSON.stringify(value)) };
}
const ready = JSON.stringify({ state: 'ready', build: 161, version: '0.00.12', notes: ['빨라짐'] });

test('a new version is installed when the owner is away', async (t) => {
  const a = app(t);
  a.updater.look();
  await until(() => a.at.quits);
  const [look, install] = a.calls();
  assert.equal(look, `update-look /connection.json ${a.folder}`);
  assert.equal(install, `update-install ${a.folder} /Applications/MuseLens.app ${a.data} ${process.pid} 160 --hidden`);
  assert.equal(a.updater.view().state, 'installing');
  a.updater.consider();
  assert.equal(a.at.quits, 1);
});

test('nothing happens while the owner uses the app, unless it is wanted', async (t) => {
  const a = app(t, { inUse: true, visible: true });
  a.updater.answered(ready);
  assert.deepEqual(a.calls(), []);
  assert.equal(a.updater.view().state, 'ready');
  assert.match(a.updater.view().text, /빨라짐/);
  a.updater.install();
  await until(() => a.at.quits);
  assert.match(a.calls()[0], / 160$/);
});

test('a release that needs the owner waits for the click', async (t) => {
  const a = app(t);
  a.updater.answered(JSON.stringify({ ...JSON.parse(ready), asks: true }));
  a.updater.tick();
  assert.deepEqual(a.calls().filter((c) => c.startsWith('update-install')), []);
  assert.match(a.updater.view().text, /누르셔야/);
  a.updater.answered(JSON.stringify({ ...JSON.parse(ready), asks: true }));
  assert.deepEqual(a.at.told, ['0.00.12']);
  a.note('last.json', { build: 161, version: '0.00.12', problem: 'no_server', at: '2027-01-01T00:00:00Z', failures: 1 });
  assert.match(a.updater.view().text, /다시 누르시면/);
  a.updater.install();
  await until(() => a.at.quits);
});

test('a click counts only for the release that was clicked', async (t) => {
  const a = app(t, { work: 'run' });
  a.updater.answered(ready);
  a.updater.install();
  assert.equal(a.updater.view().state, 'installing');
  a.updater.answered(JSON.stringify({ state: 'ready', build: 162, version: '0.00.13', notes: [], asks: true }));
  a.at.work = 'none';
  a.updater.consider();
  assert.equal(a.updater.view().state, 'ready');
  assert.deepEqual(a.calls().filter((c) => c.startsWith('update-install')), []);
});

test('a run is asked for a pause first, and captions are waited for', async (t) => {
  const a = app(t, { work: 'run' });
  a.updater.answered(ready);
  assert.equal(a.at.asked, 1);
  a.at.work = 'captions';
  a.updater.tick();
  assert.equal(a.at.asked, 1);
  assert.deepEqual(a.calls().filter((c) => c.startsWith('update-install')), []);
  a.at.work = 'none';
  await until(() => (a.updater.consider(), a.at.quits));
});

test('a version that did not work waits a day, three times at most, and can be wanted', async (t) => {
  const a = app(t);
  const last = { build: 161, version: '0.00.12', problem: 'no_server', at: '2027-01-01T00:00:00Z', failures: 1 };
  a.note('last.json', last);
  a.at.now += 3_600_000;
  a.updater.answered(ready);
  assert.deepEqual(a.calls(), []);
  assert.deepEqual([a.updater.view().state, a.updater.view().now], ['failed', true]);
  assert.match(a.updater.view().text, /서버에 닿지 못했습니다.*하루쯤 뒤/);
  a.note('last.json', { ...last, failures: 3 });
  a.at.now += 3 * 86_400_000;
  a.updater.consider();
  assert.match(a.updater.view().text, /더는 스스로/);
  assert.deepEqual(a.calls(), []);
  // Another release starts anew.
  a.note('last.json', { ...last, build: 150, failures: 3 });
  a.updater.consider();
  await until(() => a.at.quits);
});

test('the app stays when it cannot be replaced', async (t) => {
  const a = app(t, { stays: true });
  a.updater.answered(ready);
  await until(() => a.updater.view().state === 'failed');
  assert.equal(a.at.quits, 0);
  assert.match(a.updater.view().text, /응용 프로그램 폴더/);
});

test('a new version says that it runs, and that it works once the server answered', async (t) => {
  const a = app(t, { ready: false });
  a.updater.begin();
  assert.equal(existsSync(join(a.folder, 'running')), false);
  a.note('trial.json', { build: 160 });
  a.updater.begin();
  assert.equal(readFileSync(join(a.folder, 'running'), 'utf8'), String(process.pid));
  assert.equal(existsSync(join(a.folder, 'works')), false);
  a.updater.connected();
  assert.equal(readFileSync(join(a.folder, 'works'), 'utf8'), '160');
  await until(() => a.calls().some((c) => c.endsWith(' 160 --resume')));
  a.updater.close();
  assert.equal(existsSync(join(a.folder, 'closed')), false);

  const b = app(t);
  b.note('trial.json', { build: 160 });
  b.updater.begin();
  b.updater.tick();
  await until(() => b.calls().length === 1);
  b.updater.close();
  assert.equal(existsSync(join(b.folder, 'closed')), true);
});

test('the owner can see whether this is the newest version', async (t) => {
  const a = app(t, { inUse: true });
  const seen = () => [a.updater.view().state, a.updater.view().title];
  assert.deepEqual(seen(), ['unknown', '새 버전이 있는지 곧 확인합니다']);
  a.updater.answered(undefined);
  assert.deepEqual(seen(), ['unknown', '새 버전을 확인하지 못했습니다']);
  a.updater.answered('{"state":"none"}\n');
  assert.deepEqual(seen(), ['latest', '최신 버전입니다']);
  a.updater.answered('{"state":"off"}\n');
  assert.equal(a.updater.view().state, 'unknown');
  a.updater.answered(`{"state":"fetching","version":"0.00.12"}\n${ready}\n`);
  assert.deepEqual(seen(), ['ready', '0.00.12 버전이 나왔습니다']);
});

test('a release is told of while its bytes come', async (t) => {
  const a = app(t, { inUse: true, before: '{"state":"fetching","version":"0.00.12"}' });
  a.updater.look();
  await until(() => a.updater.view().state === 'fetching');
  assert.equal(a.updater.view().title, '0.00.12 버전을 받는 중입니다');
  await until(() => a.updater.view().state === 'ready');
});

test('nothing is asked before this computer is connected', (t) => {
  const a = app(t, { enrolled: null });
  a.at.enrolled = undefined;
  const none = new Updater({ engine: '/none', data: a.data, build: 160, enrolled: () => null, changed() {} });
  none.look();
  assert.equal(none.view(), undefined);
  assert.deepEqual(a.calls(), []);
});

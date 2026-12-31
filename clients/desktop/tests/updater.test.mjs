import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { endPrograms, ofScripts, SCRIPT } from './host/system.mjs';

const { Updater, reason } = await ofScripts('src/main/upkeep/updater.ts');


const until = async (probe) => {
  for (const end = Date.now() + 10_000; Date.now() < end; await new Promise((done) => setTimeout(done, 20)))
    if (probe()) return;
  throw new Error('Not reached');
};

/** An app whose engine is a small script. */
function app(t, { ready = true, stays = false, before = '', answer = JSON.stringify(ready ? { state: 'ready', build: 161, version: '0.00.12', notes: ['빨라짐'] } : { state: 'none' }), ...more } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'muselens-updater-'));
  const engine = join(home, 'engine');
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
  const answer = ${JSON.stringify(answer)};
  setTimeout(() => (answer === null ? process.exit(1) : console.log(answer)), before ? 500 : 0);
} else if (${stays}) process.exitCode = 1;
else {
  console.log('waiting');
  process.stdin.on('error', () => {}).on('close', () => note('ended')).resume();
}
`,
  );
  const at = { work: 'none', inUse: false, visible: false, now: Date.parse('2027-01-01'), quits: 0, asked: 0, told: [], left: [], gaveUp: [], logged: [], ...more };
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
    startsAway: () => at.away ?? true,
    leaves: (version) => at.left.push(version),
    asks: (version) => at.told.push(version),
    gaveUp: (version, why) => at.gaveUp.push([version, why]),
    log: (level, fields) => at.logged.push([level, fields.code, fields.problem]),
    quit: () => at.quits++,
    changed: () => {},
    now: () => at.now,
  });
  t.after(async () => {
    updater.close();
    await endPrograms();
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
  // The window that the owner looked at is there again.
  assert.match(a.calls()[0], / 160$/);
  assert.deepEqual(a.at.left, ['0.00.12']);
});

test('a window that nobody looks at comes back as the owner wants it at a start', async (t) => {
  for (const [away, call] of [[true, / 160 --hidden$/], [false, / 160$/]]) {
    const a = app(t, { visible: true, away });
    a.updater.answered(ready);
    await until(() => a.at.quits);
    assert.match(a.calls()[0], call);
    assert.deepEqual(a.at.left, []);
  }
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

test('a release whose files another one replaced is not installed when that one did not come', async (t) => {
  for (const [end, stays] of [['{"state":"failed","problem":"server"}', false], [null, false], ['{"state":"ready","build":162,"version":"0.00.13"}', true]]) {
    const a = app(t, { inUse: true, answer: end, before: '{"state":"fetching","version":"0.00.13"}' });
    a.updater.answered(ready);
    a.updater.look();
    await until(() => a.at.logged.length === 2);
    assert.equal(a.updater.view().version, stays ? '0.00.13' : undefined);
    if (stays) continue;
    a.updater.install();
    a.at.inUse = false;
    a.updater.consider();
    assert.deepEqual(a.calls().filter((c) => c.startsWith('update-install')), []);
    assert.equal(a.updater.view().state, 'unknown');
  }
});

test('without the server a new version waits, unless it is wanted', async (t) => {
  for (const wanted of [false, true]) {
    const a = app(t, { inUse: true });
    a.updater.answered(ready);
    a.updater.answered(undefined);
    a.at.inUse = false;
    a.updater.consider();
    assert.equal(a.updater.view().state, 'ready');
    if (wanted) a.updater.install();
    else a.updater.answered(ready);
    await until(() => a.at.quits);
  }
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

test('a version that did not work waits an hour and then a day, three times at most, and can be wanted', async (t) => {
  const a = app(t);
  const last = { build: 161, version: '0.00.12', problem: 'no_server', at: '2027-01-01T00:00:00Z', failures: 1 };
  a.note('last.json', last);
  a.at.now += 3_500_000;
  a.updater.answered(ready);
  assert.deepEqual(a.calls(), []);
  assert.deepEqual([a.updater.view().state, a.updater.view().now], ['failed', true]);
  assert.match(a.updater.view().text, /서버에 닿지 못했습니다.*한 시간쯤 뒤/);
  a.note('last.json', { ...last, failures: 2 });
  a.at.now += 3_600_000;
  a.updater.consider();
  assert.match(a.updater.view().text, /하루쯤 뒤/);
  assert.deepEqual(a.calls(), []);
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

test('how an update ended is logged once, and only what stays is told to the owner', (t) => {
  const a = app(t);
  const last = { build: 161, version: '0.00.12', problem: 'did_not_start', at: '2027-01-01T00:00:00Z', failures: 1 };
  const ends = (change) => {
    a.note('last.json', Object.assign(last, change));
    a.updater.tick();
    a.updater.tick();
  };
  ends({});
  ends({ problem: 'closed', at: '2027-01-02T00:00:00Z' });
  assert.deepEqual(a.at.gaveUp, []);
  ends({ problem: 'did_not_start', failures: 3, at: '2027-01-03T00:00:00Z' });
  ends({ problem: 'no_space', failures: 1, at: '2027-01-04T00:00:00Z' });
  ends({ problem: null, at: '2027-01-05T00:00:00Z' });
  assert.deepEqual(a.at.gaveUp.map(([version, why]) => [version, why.slice(0, 7)]), [['0.00.12', '새 버전이 열'], ['0.00.12', '디스크에 빈 ']]);
  assert.deepEqual(a.at.logged.filter(([, code]) => code === 'update_ended'), [
    ['WARN', 'update_ended', 'did_not_start'], ['WARN', 'update_ended', 'closed'], ['WARN', 'update_ended', 'did_not_start'],
    ['WARN', 'update_ended', 'no_space'], ['INFO', 'update_ended', undefined],
  ]);
});

test('an attempt that cannot begin says why, and another one follows after a while', async (t) => {
  const a = app(t);
  // The copy of the engine that replaces the app cannot be written over a folder.
  const helper = join(a.folder, process.platform === 'win32' ? 'muselens-renew.exe' : 'muselens-update');
  mkdirSync(join(helper, 'x'), { recursive: true });
  a.updater.answered(ready);
  assert.deepEqual([a.at.quits, a.updater.view().state, a.updater.view().now], [0, 'failed', true]);
  assert.match(a.updater.view().text, /설치하지 못했습니다.*한 시간 뒤/);
  assert.doesNotMatch(a.updater.view().text, /응용 프로그램 폴더/);
  // A run stops for each attempt, so the next ones are a day apart.
  a.at.now += 3_600_000;
  a.updater.consider();
  assert.match(a.updater.view().text, /하루 뒤/);
  rmSync(helper, { recursive: true });
  a.at.now += 23 * 3_600_000;
  a.updater.consider();
  assert.equal(a.at.quits, 0);
  a.at.now += 3_600_000;
  a.updater.consider();
  await until(() => a.at.quits);
});

test('a wish of Windows for an administrator is told apart from a refusal', () => {
  const wish = Object.assign(Error(), { code: 'EACCES', syscall: 'spawn C:\\muselens-renew.exe' });
  assert.equal(reason(wish, 'win32'), 'needs_administrator');
  assert.equal(reason(wish, 'darwin'), 'not_allowed');
  assert.equal(reason(Object.assign(Error(), { code: 'EACCES', syscall: 'open' }), 'win32'), 'not_allowed');
  assert.equal(reason(undefined), 'not_installed');
});

test('the same trouble with looking fills no log, and a full disk is named', (t) => {
  const a = app(t);
  for (let i = 0; i < 3; i++) a.updater.answered('{"state":"failed","problem":"no_space"}\n');
  assert.match(a.updater.view().text, /공간/);
  a.updater.answered(undefined);
  assert.deepEqual(a.at.logged, [['WARN', 'update_looked', 'no_space'], ['WARN', 'update_looked', 'no_answer']]);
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
  await until(() => a.calls().some((c) => c.endsWith(' 160 --resume --hidden')));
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
  a.updater.answered('{"state":"coming","version":"0.00.12"}\n');
  assert.deepEqual(seen(), ['fetching', '0.00.12 버전을 서버가 준비하는 중입니다']);
  a.updater.answered('{"state":"off"}\n');
  assert.equal(a.updater.view().state, 'unknown');
  a.updater.answered(`{"state":"fetching","version":"0.00.12"}\n${ready}\n`);
  assert.deepEqual(seen(), ['ready', '0.00.12 버전이 나왔습니다']);
});

test('a version that the server gets ready is looked for sooner, also when the server is away once', async (t) => {
  const a = app(t, { ready: false });
  const later = (minutes) => {
    a.at.now += minutes * 60_000;
    a.updater.tick();
  };
  const coming = '{"state":"coming","version":"0.00.12"}';
  a.updater.look();
  await until(() => a.updater.view().state === 'latest');
  for (const answer of [coming, '{"state":"failed","problem":"server"}']) {
    a.updater.answered(coming);
    a.updater.answered(answer);
    const before = a.calls().length;
    later(0.5);
    assert.equal(a.calls().length, before);
    later(0.5);
    await until(() => a.calls().length === before + 1 && a.updater.view().state === 'latest');
  }
});

test('a server that was renewed is asked at once', async (t) => {
  const a = app(t, { ready: false });
  a.updater.look();
  await until(() => a.updater.view().state === 'latest');
  for (const [build, calls] of [[undefined, 1], [160, 1], [160, 1], [161, 2]]) {
    a.updater.server(build);
    a.updater.tick();
    await until(() => a.calls().length === calls);
  }
});

test('an update that failed before this version is only among the past ones', (t) => {
  const a = app(t);
  a.note('last.json', { build: 152, version: '0.00.10', problem: 'needs_administrator', at: '2027-01-01T00:00:00Z', failures: 3 });
  a.updater.tick();
  assert.equal(a.updater.view().title, '새 버전이 있는지 곧 확인합니다');
  assert.equal(a.updater.ended.length, 1);
});

test('a release is told of while its bytes come', async (t) => {
  const a = app(t, { inUse: true, before: '{"state":"fetching","version":"0.00.12"}' });
  a.updater.look();
  await until(() => a.updater.view().state === 'fetching');
  assert.equal(a.updater.view().title, '0.00.12 버전을 받는 중입니다');
  await until(() => a.updater.view().state === 'ready');
});

test('how the updates ended is kept, also after a restart', (t) => {
  const a = app(t);
  assert.deepEqual([a.updater.ended, a.updater.returned()], [[], undefined]);
  const end = (day, problem, build = 161) => a.note('last.json', { build, version: '0.00.12', problem, at: `2027-01-${String(day).padStart(2, '0')}T00:00:00Z`, failures: 1 });
  end(1, 'no_server');
  // Before the first look the card says it already.
  assert.deepEqual([a.updater.view().state, a.updater.view().now], ['failed', false]);
  assert.match(a.updater.returned(), /0\.00\.12 버전에서 앞 버전으로 돌아왔습니다\. .*서버에 닿지/);
  a.updater.tick();
  a.updater.tick();
  end(2, 'no_space');
  a.updater.tick();
  end(3, 'no_server', 160);
  a.updater.tick();
  end(4, null, 160);
  a.updater.tick();
  assert.equal(a.updater.returned(), undefined);
  const again = new Updater({ engine: '/none', data: a.data, build: 160, enrolled: () => null, changed() {} });
  for (const updater of [a.updater, again])
    assert.deepEqual(updater.ended.map(({ title }) => title), [
      '0.00.12 버전으로 바뀌었습니다', '0.00.12 버전에서 되돌리지 못해 그대로 씁니다', '0.00.12 버전으로 바꾸지 못했습니다', '0.00.12 버전에서 앞 버전으로 돌아왔습니다',
    ]);
  for (let day = 5; day < 25; day++) {
    end(day, 'closed');
    a.updater.tick();
  }
  assert.equal(a.updater.ended.length, 10);
  for (const damaged of ['{', '7', '[null, 5, {"version": 1}]']) {
    writeFileSync(join(a.folder, 'ends.json'), damaged);
    assert.deepEqual(new Updater({ engine: '/none', data: a.data, build: 160 }).ended, []);
  }
});

test('the owner can have the server asked at once', async (t) => {
  const a = app(t, { ready: false });
  assert.equal(a.updater.view().look, true);
  assert.equal(a.updater.check(), true);
  assert.deepEqual([a.updater.view().title, a.updater.view().look], ['새 버전이 있는지 확인하는 중입니다', false]);
  assert.equal(a.updater.check(), true);
  await until(() => a.updater.view().state === 'latest');
  assert.equal(a.updater.view().look, true);
  assert.equal(a.calls().length, 1);
  // A new version that has yet to show that it works looks for no other one.
  a.note('trial.json', { build: 160 });
  a.updater.begin();
  assert.equal(a.updater.check(), false);
  assert.match(a.updater.view().title, /잘 되는지 보는 중/);
  a.updater.connected();
  assert.equal(a.updater.view().state, 'latest');
});

test('nothing is asked before this computer is connected', (t) => {
  const a = app(t, { enrolled: null });
  a.at.enrolled = undefined;
  const none = new Updater({ engine: '/none', data: a.data, build: 160, enrolled: () => null, changed() {} });
  none.look();
  assert.equal(none.view(), undefined);
  assert.deepEqual(a.calls(), []);
});

test('the window that the owner pressed in comes back, also when it was put away meanwhile', async (t) => {
  const a = app(t, { visible: true, work: 'captions' });
  a.updater.answered(ready);
  a.updater.install();
  a.at.visible = false;
  a.at.work = 'none';
  await until(() => (a.updater.consider(), a.at.quits));
  assert.match(a.calls().at(-1), / 160$/);
});

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { tmpdir } from 'node:os';
import { CaptionFolder } from '../out/test/host/captions/program.mjs';
import { mac as macSystem } from '../out/test/host/mac/system.mjs';
import { windows as windowsSystem } from '../out/test/host/windows/system.mjs';
import { captionsView } from '../out/test/captions.mjs';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { parseCommand } from '../out/test/commands.mjs';
import { command as macAccepts } from '../out/test/host-mac.mjs';
import { command as windowsAccepts } from '../out/test/host-windows.mjs';

const HERE = process.platform === 'win32' ? '이 PC' : '이 Mac';
const NAMES = { ours: 'muselens-captions', kept: 'muselens-captions' };

test('the report of the caption program is read again when it was written again', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const captions = new CaptionFolder(folder, folder, NAMES, () => assert.fail('nothing asked for it'));
  assert.equal(captions.report(), undefined);
  writeFileSync(join(folder, 'config.json'), '{}');
  const state = join(folder, 'worker.json');
  writeFileSync(state, '{"state":"unavailable"}');
  assert.equal(captions.report().away, true);
  writeFileSync(`${state}.next`, '{"state":"idle"}');
  renameSync(`${state}.next`, state);
  assert.equal(captions.report().away, false);
  const server = join(folder, 'no-server.json');
  writeFileSync(server, '{}');
  assert.equal(captions.report().no_server, true);
  assert.equal(captions.report().server_unread, undefined);
  writeFileSync(server, '{"v":1,"at":1,"reason":"server_unread"}');
  assert.equal(captions.report().server_unread, true);
  rmSync(server);
  assert.equal(captions.report().no_server, undefined);
});

test('the program is renewed in its folder', (t) => {
  const support = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(support, { recursive: true, force: true }));
  const helpers = join(support, 'MuseLens.app', 'Contents', 'Helpers');
  mkdirSync(helpers, { recursive: true });
  for (const name of ['muselens-captions', 'muselens-captions.exe']) writeFileSync(join(helpers, name), 'new');
  for (const [system, data, program] of [
    [macSystem, 'MuseLens', 'muselens-captions'],
    [windowsSystem, 'MuseLens', 'muselens-captions.exe'],
  ]) {
    const root = join(support, data);
    const folder = join(root, 'Captions');
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, 'config.json'), '{}');
    writeFileSync(join(folder, program), 'old');
    system.captionProgram({ root }, helpers).renew();
    assert.equal(readFileSync(join(folder, program), 'utf8'), 'new');
    assert.equal(readFileSync(join(folder, 'app-contents'), 'utf8'), dirname(helpers));
  }
});

test('a renewed program is started, and once more when the system ended it', async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const helpers = join(folder, 'Helpers');
  mkdirSync(helpers);
  writeFileSync(join(helpers, NAMES.ours), 'new');
  writeFileSync(join(folder, 'config.json'), '{}');
  let begun = 0;
  const captions = new CaptionFolder(folder, helpers, NAMES, () => (begun++, Promise.resolve(true)), [1, 5]);
  // The setup starts the first one itself.
  captions.renew();
  await new Promise((done) => setTimeout(done, 200));
  assert.equal(begun, 0);
  writeFileSync(join(folder, NAMES.kept), 'old');
  captions.renew();
  await new Promise((done) => setTimeout(done, 200));
  assert.equal(begun, 2);
  // It is the same one now.
  captions.renew();
  await new Promise((done) => setTimeout(done, 200));
  assert.equal(begun, 2);
});

test('a program that the system does not start is told until it starts', async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  writeFileSync(join(folder, 'config.json'), '{}');
  const told = t.mock.method(console, 'error', () => {});
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  let answer = () => Promise.resolve(false);
  const captions = new CaptionFolder(folder, folder, NAMES, () => answer());
  const woken = async () => {
    captions.wake(false);
    await new Promise(setImmediate);
    t.mock.timers.tick(20_000);
    return captions.report().refused;
  };
  assert.equal(captions.report().refused, undefined);
  assert.equal(await woken(), true);
  answer = () => Promise.reject(new Error('no engine'));
  assert.equal(await woken(), true);
  assert.equal(told.mock.calls.filter(({ arguments: [text] }) => text.startsWith('The system does not start')).length, 1, 'the log hears of it once');
  // The system started it by itself since.
  writeFileSync(join(folder, 'recent.json'), JSON.stringify({ v: 1, at: 2_000_000, written: 1, now: null, done: [] }));
  assert.equal(captions.report().refused, undefined);
  rmSync(join(folder, 'recent.json'));
  assert.equal(captions.report().refused, true);
  answer = () => Promise.resolve(true);
  assert.equal(await woken(), undefined);
});

test('photos without a caption are told with their reason and tried again when the owner asks', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  let begun = 0;
  const captions = new CaptionFolder(folder, folder, NAMES, () => (begun++, Promise.resolve(true)));
  assert.equal(captions.retry(null), false, 'nothing is set up here');
  assert.equal(begun, 0);
  writeFileSync(join(folder, 'config.json'), '{}');
  const lost = { id: 386113, sha256: null, reason: 'format_long', text: 'Too long', at: 5 };
  const report = { v: 1, at: 1, written: 3, now: null, done: [] };
  const tell = (more) => writeFileSync(join(folder, 'recent.json'), JSON.stringify({ ...report, ...more }));
  tell({ given_up: [lost, { id: 'x' }], given_up_total: 1 });
  const seen = captions.report();
  assert.deepEqual([seen.given_up, seen.given_up_total, seen.retrying], [[lost], 1, undefined]);
  const shown = captionsView(mac, { report: seen, waiting: 1 });
  assert.deepEqual([shown.waiting, shown.given_up_total, shown.given_up], [0, 1, [{ id: 386113, reason: '글이 너무 깁니다', text: 'Too long', at: 5 }]]);
  // One that has a caption and got no other is none of those that are left.
  tell({ given_up: [lost], given_up_total: 1, given_up_without: 0 });
  assert.equal(captionsView(mac, { report: captions.report(), waiting: 1 }).waiting, 1);
  const asked = () => JSON.parse(readFileSync(join(folder, 'retry'), 'utf8'));
  assert.equal(captions.retry([7]), true);
  captions.retry([386113, 7]);
  assert.equal(begun, 1, 'one start is enough for both');
  assert.deepEqual(asked(), [7, 386113]);
  assert.equal(captionsView(mac, { report: captions.report() }).retrying, true);
  captions.retry(null);
  captions.retry([7]);
  assert.equal(asked(), null);
  // The program of an earlier version tells nothing about them.
  tell({});
  assert.equal(captionsView(mac, { report: captions.report(), waiting: 1 }).waiting, 1);
});

test('only photos can be tried again', () => {
  for (const photos of [null, [1], [386113, 7]]) assert.deepEqual(parseCommand({ type: 'caption-retry', photos }), { type: 'caption-retry', photos });
  for (const photos of [undefined, [], [0], ['1'], [1.5], 'all', Array(201).fill(1)]) assert.equal(parseCommand({ type: 'caption-retry', photos }), undefined);
});

const base = {
  version: '0.00.10',
  connection: { phase: 'ready', bootstrapSelected: true },
  profiles: [],
  selectedProfile: '',
  mode: 'one',
  recovery: { current: null, saved: [], canSave: false },
  run: { phase: 'idle', startedAt: null, progress: null },
  preferences: { extensiveTracing: false },
  activity: [],
  browser: { address: '' },
};
const mac = {
  ...base,
  automaticCaptions: {
    slots: [{ provider: 'ollama', origin: 'http://127.0.0.1:11434', model: 'demo-vision' }, null, null, null],
    threshold: null,
    routing: { order: [0], observations: [{ id: 0, reason: 'ready', ms: 900 }] },
  },
};
const save = { type: 'caption-save', slot: 1, address: 'http://10.0.0.2:11434', model: 'demo-vision' };

test('the screen shows three computers with what is known of each', () => {
  const a = viewFromState(mac).engine.captions;
  assert.equal(a.computers.length, 3);
  const { detail, ...first } = a.computers[0];
  assert.match(detail, /\d+GB$/);
  assert.deepEqual(first, { slot: 0, name: HERE, own: true, address: 'http://127.0.0.1:11434', model: 'demo-vision', saved: true, removable: false, state: 'ready', status: '쓸 수 있음', place: 1, seconds: 0.9 });
  assert.equal(a.mode, 'auto');
  assert.equal(viewFromState(base).engine.captions, undefined);
});

test('both hosts accept every request about captions', () => {
  for (const request of [
    save,
    { type: 'caption-remove', slot: 0 },
    { type: 'caption-limit', seconds: 30 },
    { type: 'caption-limit', seconds: null },
    { type: 'caption-check' },
    { type: 'caption-refresh' },
    { type: 'caption-choice', mode: 'own', order: [] },
    { type: 'caption-choice', mode: 'chosen', order: [1, 0] },
  ]) {
    const [first] = hostCommands(mac, request);
    for (const accepts of [macAccepts, windowsAccepts]) assert.doesNotThrow(() => accepts(first), request.type);
  }
  assert.deepEqual(hostCommands(mac, { type: 'caption-remove', slot: 2 }), []);
  assert.deepEqual(hostCommands(mac, { type: 'caption-choice', mode: 'chosen', order: [] }), []);
  // The hosted service has no place on the screen, and stays the last resort that it was.
  const { slots } = mac.automaticCaptions;
  const hosted = { ...mac, automaticCaptions: { ...mac.automaticCaptions, slots: [slots[0], slots[0], null, { provider: 'claude', origin: 'https://example.invalid/v1/messages', model: 'demo' }] } };
  assert.deepEqual(hostCommands(hosted, { type: 'caption-choice', mode: 'chosen', order: [1, 0] })[0].choice.order, [1, 0, 3]);
});

test('the report of the caption program shows who writes, how fast, and when nobody can', () => {
  const two = { ...mac, automaticCaptions: { ...mac.automaticCaptions, choice: { mode: 'own', order: [] }, slots: [mac.automaticCaptions.slots[0], { provider: 'ollama', origin: 'http://10.0.0.2:11434', model: 'demo-vision' }, null, null] } };
  const done = [4000, 2000].map((ms, i) => ({ sha256: `${i}`, slot: 0, at: 10 - i, ms, reason: '', text: `포스트 ${i}` }));
  const report = { at: 1000, written: 2, away: false, done: [...done, { sha256: 'x', slot: 0, at: 1, ms: 90_000, reason: 'refused', text: '' }], now: { sha256: 'n', slot: 0, since: 900, text: '해변에서' } };
  const names = { 'http://10.0.0.2:11434': '서재 PC' };
  const at = (more, now = 2000) => viewFromState(two, { beside: { report: { ...report, ...more }, names, waiting: 3, today: 2 } }, now).engine.captions;
  const shown = captionsView(two, { report, names, waiting: 3, today: 2 }, 2000);
  assert.deepEqual(shown.computers.slice(0, 2).map((c) => [c.name, c.state, c.seconds]), [[HERE, 'using', 3], ['서재 PC', 'left_out', undefined]]);
  assert.deepEqual([shown.now.computer, shown.now.text, shown.last.length, shown.waiting, shown.today, shown.stuck], [HERE, '해변에서', 2, 3, 2, false]);
  // Broken off long ago: it is not writing any more.
  assert.equal(captionsView(two, { report }, 900 + 400_000).now, undefined);
  // The report is as old as the last run of the program, so the list of computers decides.
  assert.equal(at({ away: true, now: undefined }).stuck, false);
  two.automaticCaptions.routing = { order: [], observations: [{ id: 0, reason: 'offline', ms: null }] };
  assert.equal(at({ away: true, now: undefined }).stuck, true);
  // Without the server no computer has anything to write.
  assert.deepEqual([at({}).halted, at({ no_server: true }).halted], [false, 'captions_no_server']);
  assert.equal(at({ no_server: true, server_unread: true }).halted, 'server_unread');
  // A program that does not start told all the rest before.
  assert.equal(at({ now: undefined, no_server: true, refused: true }).halted, 'captions_not_started');
  assert.equal(captionsView(two, { report: { ...report, refused: true }, waiting: 3 }, 2000).halted, false, 'it writes, so it runs');
});

test('only well formed caption requests of the screen pass', () => {
  assert.deepEqual(parseCommand({ ...save, address: 'http://10.0.0.2:11434/' }), save);
  for (const bad of [{ ...save, slot: 3 }, { ...save, address: 'file:///x' }, { ...save, model: '' }, { ...save, key: 'k' }, { type: 'caption-limit', seconds: 0 }])
    assert.equal(parseCommand(bad), undefined);
});

test('the first setup takes the best model of this computer, or says what is missing', async () => {
  const { EngineBackend } = await import('../out/test/engine-backend.mjs');
  const asked = async (captionHome, command, saves = { ok: true, message: '' }) => {
    const state = { ...mac, automaticCaptions: undefined };
    const sent = [];
    const backend = new EngineBackend();
    backend.host = { setHandsOn() {}, controller: { enrolled: '/connection.json', state, async execute(request) {
      sent.push(request);
      if (request.type === 'caption-status') state.captionHome = captionHome;
      else if (saves.ok) state.automaticCaptions = mac.automaticCaptions;
      return request.type === 'caption-status' ? { ok: true, message: '' } : saves;
    } } };
    const answer = await backend.command(command);
    return { answer, sent, setup: backend.view().engine.captionSetup };
  };
  const home = { archive: '4c5e29dd-2b0c-4b1e-9d6f-0a4f3a1f7b11', ollama: true, address: 'http://127.0.0.1:12000', models: ['best', 'other'] };
  for (const right of [{ type: 'caption-setup' }, { type: 'caption-setup', model: 'demo:8b' }]) assert.deepEqual(parseCommand(right), right);
  for (const wrong of ['', 'a b', 1, null]) assert.equal(parseCommand({ type: 'caption-setup', model: wrong }), undefined);
  const first = await asked(home, { type: 'caption-setup' });
  assert.equal(first.answer.ok, true);
  assert.equal(first.setup, undefined);
  assert.doesNotThrow(() => macAccepts(first.sent[1]));
  assert.deepEqual([first.sent.length, first.sent[1].model, first.sent[1].slot, first.sent[1].origin], [2, 'best', 1, home.address]);
  assert.equal((await asked(home, { type: 'caption-setup', model: 'other' })).sent[1].model, 'other');
  // Another computer can begin too, also while this one has no Ollama.
  const other = await asked({ ...home, ollama: false, models: [] }, save);
  assert.deepEqual([other.answer.ok, other.sent[1].origin], [true, save.address]);
  for (const [found, state] of [[{ ...home, ollama: false, models: [] }, 'captions_no_ollama'], [{ ...home, models: [] }, 'captions_no_model'], [{ ollama: true, models: ['best'] }, 'captions_no_server'], [{ ollama: true, models: ['best'], trouble: 'files_unreadable' }, 'files_unreadable']]) {
    const { answer, sent, setup } = await asked(found, { type: 'caption-setup' });
    assert.deepEqual([answer.ok, answer.code, sent.length, setup.state], [false, 'not_installed', 1, state]);
  }
  const failed = await asked(home, { type: 'caption-setup' }, { ok: false, message: 'captions_setup_failed' });
  assert.match(failed.answer.message, /캡션 프로그램을 시작하지 못했습니다/);
  assert.equal(failed.setup.state, 'ready');
  assert.match((await asked(home, { type: 'caption-limit', seconds: 30 })).answer.message, /captions setup/);
});

test('before the app is connected nothing about captions changes, whatever the system keeps', async () => {
  const { EngineBackend } = await import('../out/test/engine-backend.mjs');
  for (const state of [mac, { ...mac, automaticCaptions: undefined }]) {
    const sent = [];
    const backend = new EngineBackend();
    backend.host = { setHandsOn() {}, controller: { enrolled: null, state, execute: async ({ type }) => (sent.push(type), { ok: true, message: '' }) } };
    for (const command of [save, { type: 'caption-remove', slot: 0 }, { type: 'caption-limit', seconds: 30 }, { type: 'caption-choice', mode: 'own', order: [] }])
      assert.equal((await backend.command(command)).code, 'not_connected', command.type);
    assert.deepEqual(sent, []);
  }
});

test('the caption list stays as it was until a change is done, and changes run in turn', async () => {
  const { EngineBackend } = await import('../out/test/engine-backend.mjs');
  let now = { ...mac, automaticCaptions: { ...mac.automaticCaptions, threshold: 20 } };
  const sent = [];
  let release;
  const backend = new EngineBackend();
  backend.host = {
    setHandsOn() {},
    controller: {
      enrolled: '/connection.json',
      get state() { return now; },
      async execute(request) {
        sent.push(request.type);
        if (request.threshold === 90 && !release) {
          now = { ...now, automaticCaptions: { ...now.automaticCaptions, threshold: 90 } };
          await new Promise((done) => { release = done; });
        }
        return { ok: true, message: '' };
      },
    },
  };
  const until = async (ready) => { while (!ready()) await new Promise((done) => setImmediate(done)); };
  backend.command({ type: 'caption-limit', seconds: 90 });
  backend.command({ type: 'caption-check' });
  await until(() => release);
  assert.deepEqual([backend.view().engine.captions.limit, backend.view().engine.captions.locked], [20, true]);
  assert.deepEqual(sent, ['auto-captions']);
  release();
  await until(() => sent.length === 2 && !backend.view().engine.captions.locked);
  assert.equal(backend.view().engine.captions.limit, 90);
});

test('the computer that writes is told with its model, and why the first one does not', () => {
  const see = ({ reasons = ['ready', 'ready', 'ready'], choice, ...more } = {}) => {
    const slots = [['http://127.0.0.1:11434', 'own:8b'], ['http://10.0.0.2:11434', 'other:30b'], ['http://10.0.0.3:11434', 'third:8b']]
      .map(([origin, model]) => ({ provider: 'ollama', origin, model }));
    const good = [1, 0, 2].filter((id) => ['ready', 'slow_local'].includes(reasons[id]));
    const automaticCaptions = { slots, threshold: null, ...(choice ? { choice } : {}), routing: { order: good, observations: reasons.map((reason, id) => ({ id, reason, ms: null })) } };
    const { report = {}, waiting = 3 } = more;
    return captionsView({ automaticCaptions }, { report: { written: 0, done: [], away: false, ...report }, names: { 'http://10.0.0.2:11434': 'Desk' }, waiting }).use;
  };
  const writes = (slot) => ({ now: { sha256: 'a', slot, since: Date.now(), text: '' } });
  assert.deepEqual(see({ report: writes(0) }), { state: 'writing', tone: 'ok', text: '캡션 쓰는 중', computer: HERE, model: 'own:8b' });
  // Another one writes, as this computer is away.
  const other = see({ report: writes(1), reasons: ['offline', 'ready', 'ready'] });
  assert.deepEqual([other.computer, other.model, other.why], ['Desk', 'other:30b', `${HERE}: 연결되지 않음`]);
  // It could write too, so nothing is wrong with it.
  assert.equal(see({ report: writes(1) }).why, undefined);
  assert.equal(see({ report: writes(1), reasons: ['slow_local', 'ready', 'ready'] }).why, `${HERE}: 느려서 다른 컴퓨터를 먼저 씀`);
  const chosen = see({ choice: { mode: 'chosen', order: [2, 1] }, reasons: ['ready', 'ready', 'changed_model'] });
  assert.deepEqual([chosen.state, chosen.computer, chosen.why], ['next', 'Desk', '10.0.0.3: third:8b 모델이 바뀌어 다시 저장해야 함']);
  assert.equal(see({ choice: { mode: 'chosen', order: [2, 1] }, reasons: ['ready', 'ready', 'missing_model'] }).why, '10.0.0.3: Ollama에 third:8b 모델이 없음');
  assert.equal(see({ waiting: 0 }).state, 'resting');
  const none = see({ reasons: ['offline', 'offline', 'timed_out'] });
  assert.deepEqual([none.state, none.computer, none.why], ['none', HERE, `${HERE}: 연결되지 않음`]);
  assert.equal(see({ report: { no_server: true } }).state, 'no_server');
  assert.deepEqual([see({ report: { refused: true } }).state, see({ report: { refused: true } }).tone], ['not_started', 'warn']);
  assert.equal(captionsView({ automaticCaptions: { slots: [{ provider: 'ollama', origin: 'http://10.0.0.2:11434', model: 'm' }, null, null, null], threshold: null } }).use.state, 'checking');
});

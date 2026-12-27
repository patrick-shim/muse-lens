import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { MacCaptions } from '../out/test/mac-captions.mjs';
import { captionsView } from '../out/test/captions.mjs';
import { hostCommands, viewFromState } from '../out/test/engine-view.mjs';
import { parseCommand } from '../out/test/commands.mjs';
import { command as macAccepts } from '../out/test/host-mac.mjs';
import { command as windowsAccepts } from '../out/test/host-windows.mjs';

test('the report of the caption program is read again when it was written again', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const captions = new MacCaptions(folder, folder, () => assert.fail('nothing asked for it'));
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
  rmSync(server);
  assert.equal(captions.report().no_server, undefined);
});

test('the program is renewed under the name that its folder knows', (t) => {
  const support = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(support, { recursive: true, force: true }));
  const helpers = join(support, 'MuseLens.app', 'Contents', 'Helpers');
  mkdirSync(helpers, { recursive: true });
  writeFileSync(join(helpers, 'muselens-captions'), 'new');
  for (const [data, program] of [['InstagramScrapper', 'scrapper-captions'], ['MuseLens', 'muselens-captions']]) {
    const folder = join(support, data, 'Captions');
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, 'config.json'), '{}');
    new MacCaptions(folder, helpers).renew();
    assert.equal(readFileSync(join(folder, program), 'utf8'), 'new');
  }
});

test('photos without a caption are told with their reason and tried again when the owner asks', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  let begun = 0;
  const captions = new MacCaptions(folder, folder, () => void begun++);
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
  preferences: { theme: 'system' },
  activity: [],
  browser: { address: '' },
};
const digest = 'a'.repeat(64);
const mac = {
  ...base,
  automaticCaptions: {
    slots: [{ provider: 'ollama', origin: 'http://127.0.0.1:11434', model: 'demo-vision' }, null, null, null],
    threshold: null,
    routing: { order: [0], observations: [{ id: 0, reason: 'ready', ms: 900 }] },
  },
};
const windows = {
  ...base,
  automaticCaptions: {
    enabled: true,
    threshold: 20,
    targets: [
      { id: 0, origin: 'http://127.0.0.1:11434', model: 'demo-vision', digest, approved: true },
      { id: 1, origin: 'http://10.0.0.2:11434', model: 'demo-vision', digest: '', approved: false },
      { id: 2, origin: '', model: '', digest: '', approved: false },
    ],
  },
  captionPlan: { order: [0], observations: [{ id: 0, reason: 'slow_only', ms: 30000 }] },
};
const save = { type: 'caption-save', slot: 1, address: 'http://10.0.0.2:11434', model: 'demo-vision' };

test('both hosts show three computers with what is known of each', () => {
  const a = viewFromState(mac).engine.captions;
  assert.equal(a.computers.length, 3);
  const { detail, ...first } = a.computers[0];
  assert.match(detail, /\d+GB$/);
  assert.deepEqual(first, { slot: 0, name: '이 Mac', own: true, address: 'http://127.0.0.1:11434', model: 'demo-vision', saved: true, removable: false, state: 'ready', status: '쓸 수 있음', place: 1, seconds: 0.9 });
  assert.equal(a.mode, 'auto');
  assert.equal(a.watch, true);
  const b = viewFromState(windows).engine.captions;
  assert.deepEqual([b.computers[0].status, b.computers[1].saved, b.limit, b.watch], ['느리지만 이것만 있어 씀', false, 20, false]);
  assert.equal(viewFromState(base).engine.captions, undefined);
});

test('the macOS host accepts every request about captions', () => {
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
    assert.doesNotThrow(() => macAccepts(first), request.type);
  }
  assert.deepEqual(hostCommands(mac, { type: 'caption-remove', slot: 2 }), []);
  assert.deepEqual(hostCommands(mac, { type: 'caption-choice', mode: 'chosen', order: [] }), []);
  assert.deepEqual(hostCommands(windows, { type: 'caption-choice', mode: 'own', order: [] }), []);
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
  assert.deepEqual(shown.computers.slice(0, 2).map((c) => [c.name, c.state, c.seconds]), [['이 Mac', 'using', 3], ['서재 PC', 'left_out', undefined]]);
  assert.deepEqual([shown.now.computer, shown.now.text, shown.last.length, shown.waiting, shown.today, shown.stuck], ['이 Mac', '해변에서', 2, 3, 2, false]);
  // Broken off long ago: it is not writing any more.
  assert.equal(captionsView(two, { report }, 900 + 400_000).now, undefined);
  // The report is as old as the last run of the program, so the list of computers decides.
  assert.equal(at({ away: true, now: undefined }).stuck, false);
  two.automaticCaptions.routing = { order: [], observations: [{ id: 0, reason: 'offline', ms: null }] };
  assert.equal(at({ away: true, now: undefined }).stuck, true);
  // Without the server no computer has anything to write.
  assert.deepEqual([at({}).no_server, at({ no_server: true }).no_server], [false, true]);
});

test('on Windows photos go only to the model the host found', () => {
  const [lookup, then] = hostCommands(windows, save);
  assert.doesNotThrow(() => windowsAccepts(lookup));
  assert.equal(then(windows), undefined, 'nothing is saved before the model was found');
  const found = { ...windows, captionModelLookup: { id: 1, origin: save.address, model: save.model, digest } };
  const routing = then(found);
  assert.doesNotThrow(() => windowsAccepts(routing));
  assert.deepEqual(routing.settings.targets[1], { id: 1, origin: save.address, model: save.model, digest, approved: true });
  const other = { ...windows, captionModelLookup: { id: 1, origin: save.address, model: 'another', digest } };
  assert.equal(then(other), undefined);
  for (const request of [{ type: 'caption-remove', slot: 1 }, { type: 'caption-limit', seconds: null }, { type: 'caption-check' }])
    assert.doesNotThrow(() => windowsAccepts(hostCommands(windows, request)[0]), request.type);
});

test('only well formed caption requests of the screen pass', () => {
  assert.deepEqual(parseCommand({ ...save, address: 'http://10.0.0.2:11434/' }), save);
  for (const bad of [{ ...save, slot: 3 }, { ...save, address: 'file:///x' }, { ...save, model: '' }, { ...save, key: 'k' }, { type: 'caption-limit', seconds: 0 }])
    assert.equal(parseCommand(bad), undefined);
});

test('a removed computer never comes back with a change that was on its way', () => {
  const found = { ...windows, captionModelLookup: { id: 2, origin: save.address, model: save.model, digest } };
  const now = { ...found, automaticCaptions: { ...found.automaticCaptions, threshold: 90, targets: found.automaticCaptions.targets.map((t) => (t.id === 0 ? { ...t, origin: '', model: '', digest: '', approved: false } : t)) } };
  const [, then] = hostCommands(windows, { ...save, slot: 2 });
  const { settings } = then(now);
  assert.equal(settings.targets[0].approved, false);
  assert.equal(settings.threshold, 90);
});

test('on Windows a permission is taken back even when no computer answers', () => {
  const two = { ...windows, automaticCaptions: { ...windows.automaticCaptions, targets: windows.automaticCaptions.targets.map((t) => (t.id === 1 ? { ...t, digest, approved: true } : t)) } };
  const [off, on] = hostCommands(two, { type: 'caption-remove', slot: 0 });
  assert.doesNotThrow(() => windowsAccepts(off));
  assert.deepEqual([off.settings.enabled, off.settings.targets[0].approved, off.settings.targets[0].origin], [false, false, '']);
  const again = on({ ...two, automaticCaptions: off.settings });
  assert.deepEqual([again.settings.enabled, again.settings.targets[0].approved], [true, false]);
  assert.equal(hostCommands(windows, { type: 'caption-remove', slot: 0 }).length, 1, 'nothing left to turn on for');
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
  const home = { archive: '4c5e29dd-2b0c-4b1e-9d6f-0a4f3a1f7b11', ollama: true, models: ['best', 'other'] };
  const first = await asked(home, { type: 'caption-setup' });
  assert.equal(first.answer.ok, true);
  assert.equal(first.setup, undefined);
  assert.doesNotThrow(() => macAccepts(first.sent[1]));
  assert.deepEqual([first.sent.length, first.sent[1].model, first.sent[1].slot, first.sent[1].origin], [2, 'best', 1, 'http://127.0.0.1:11434']);
  assert.equal((await asked(home, { type: 'caption-setup', model: 'other' })).sent[1].model, 'other');
  // Another computer can begin too, also while this one has no Ollama.
  const other = await asked({ ...home, ollama: false, models: [] }, save);
  assert.deepEqual([other.answer.ok, other.sent[1].origin], [true, save.address]);
  for (const [found, state] of [[{ ...home, ollama: false, models: [] }, 'captions_no_ollama'], [{ ...home, models: [] }, 'captions_no_model'], [{ ollama: true, models: ['best'] }, 'captions_no_server']]) {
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
  for (const state of [windows, mac, { ...mac, automaticCaptions: undefined }]) {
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
  let now = windows;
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
        if (request.type === 'caption-routing') {
          now = { ...now, automaticCaptions: request.settings };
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
  assert.deepEqual(sent, ['caption-routing']);
  release();
  await until(() => sent.length === 2 && !backend.view().engine.captions.locked);
  assert.equal(backend.view().engine.captions.limit, 90);
});

/** The whole of going on by itself: whatever was away, and whatever happens meanwhile, the work goes on or its owner is told. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AppSettings } from '../../out/test/app-settings.mjs';
import { EngineBackend } from '../../out/test/engine-backend.mjs';
import { Own } from '../../out/test/own.mjs';
import { app, chance, everyProfile, HAPPENS, hour, job, lost, minute, paused } from './pace-world.mjs';

const EVENTS = {
  ...HAPPENS,
  internetAway: (a) => void (a.state.noInternet = true),
  internetBack: (a) => void (a.state.noInternet = false),
};
const LOST = ['server_lost', 'storage_lost', 'engine_ended', 'page_ended', 'network_away', 'disk_full'];
const ENDS = [...LOST.map((situation) => () => lost(situation)), ...['pace_limit', 'pace_rest', 'app_update'].map((rest) => (pick) => paused(rest, pick([900, 1_234, 60, 1, 0])))];

/** The app with all that goes on by itself in it. `own` and `files` are what stays on the disk. */
function whole(t, { own, settings, updater, ...more }) {
  let backend;
  const a = app(t, { ...more, publish: (state) => backend?.publish(state) });
  backend = new EngineBackend({ own, settings, updater });
  backend.host = { setHandsOn() {}, controller: a.controller };
  return Object.assign(a, { backend });
}

/** Six things that happen by chance. An app that ended comes again with what it kept. */
async function walk(t, a, kept, below, happened) {
  const pick = (from) => from[below(from.length)];
  for (let i = 0; i < 6; i++) {
    const what = pick(Object.keys(EVENTS));
    happened.push(what);
    await EVENTS[what](a, below);
    if (what === 'close' || what === 'kill') {
      end(a);
      const { current, results, offline, noInternet } = a.state;
      a = whole(t, { ...kept, current, results });
      // The page loads for a while when the app begins.
      Object.assign(a.state, { offline, noInternet, loads: below(3) });
      await a.open();
    }
    await a.time.idle();
    if (below(2)) await a.time.advance(below(400) * 1_000);
  }
  Object.assign(a.state, { offline: false, noInternet: false, dies: 0 });
  return a;
}
/** An app that ended writes nothing any more. */
function end(a) {
  a.backend.publish = () => {};
  a.backend.close();
  a.time.ends();
}
async function begin(t, seed) {
  const below = chance(seed);
  const pick = (from) => from[below(from.length)];
  const settings = new AppSettings();
  settings.change('auto_resume', true);
  const kept = { files: new Map(), own: new Own(), settings };
  const results = [...Array.from({ length: 1 + below(3) }, () => pick(ENDS)(pick)), null];
  const a = whole(t, { ...kept, current: pick([job, everyProfile]), results });
  await a.open();
  await a.time.advance(2_000);
  assert.ok((await a.backend.command({ type: 'resume' })).ok, `seed ${seed} did not begin`);
  await a.settle();
  return { a, below, kept };
}
const seeds = Number(process.env['MUSELENS_TEST_SEEDS'] ?? 25);

test('work goes on, whatever was away and whatever happens meanwhile', async (t) => {
  for (let seed = 1; seed <= seeds; seed++) {
    const begun = await begin(t, seed);
    const happened = [];
    const a = await walk(t, begun.a, begun.kept, begun.below, happened);
    await a.time.advance(2 * hour);
    await a.settle();
    const { phase, message, situation } = a.controller.state.run;
    assert.deepEqual(a.state.results, [], `seed ${seed}: ${phase}, ${situation}, ${message} After ${happened.join(', ')}`);
    await a.controller.close();
    end(a);
  }
});

test('work that its owner paused never goes on by itself', async (t) => {
  for (let seed = 1; seed <= seeds; seed++) {
    let { a, below, kept } = await begin(t, seed);
    const happened = [];
    if (below(2)) a = await walk(t, a, kept, below, happened);
    // Everything was done before the owner came.
    if (a.state.results.length) {
      await a.backend.command({ type: 'pause' });
      await a.settle();
      const left = a.state.results.length;
      happened.push('PAUSED');
      a = await walk(t, a, kept, below, happened);
      await a.time.advance(2 * hour);
      await a.settle();
      assert.equal(a.state.results.length, left, `seed ${seed}: it went on after ${happened.join(', ')}`);
    }
    await a.controller.close();
    end(a);
  }
});

test('an app that rests finds a server that was away when it began, and rests on', async (t) => {
  const kept = { files: new Map(), own: new Own(), settings: new AppSettings() };
  let a = whole(t, { ...kept, results: [paused('pace_limit', 5 * 3_600), null] });
  await a.open();
  await a.resume();
  const ends = a.controller.state.run.retryAt;
  assert.ok(ends);
  await a.controller.close();
  end(a);
  // The new version of the app is only kept when the server answers it within five minutes.
  let connected = 0;
  const updater = { ended: [], view() {}, consider() {}, server() {}, connected: () => connected++ };
  const { results } = a.state;
  a = whole(t, { ...kept, results, updater });
  a.state.offline = true;
  await a.open();
  await a.time.advance(20_000);
  assert.deepEqual([a.controller.state.connection.phase, connected], ['error', 0]);
  a.state.offline = false;
  await a.time.advance(minute);
  await a.settle();
  assert.equal(a.controller.state.connection.phase, 'ready');
  assert.ok(connected > 0);
  assert.equal(a.controller.state.run.retryAt, ends);
  assert.equal(a.state.results.length, 1, 'it began too early');
  // It is asked no more once it answered.
  const asked = a.state.calls.length;
  await a.time.advance(hour);
  assert.equal(a.state.calls.length, asked);
  await a.time.advance(5 * hour);
  await a.settle();
  assert.deepEqual(a.state.results, []);
  await a.controller.close();
  end(a);
});

test('a run is asked once to make way for the next version, however often the updater looks', async (t) => {
  const settings = new AppSettings();
  let backend;
  const a = app(t, { current: job, publish: (state) => backend?.publish(state) });
  let asked = 0;
  let paused;
  // The post at hand takes three minutes more.
  a.state.run = async (mode, _input, host) => {
    if (mode === 'profiles') return (host.options.catalog(catalog), { result: { ok: true, message: 'Read.', summary: {} }, catalog, exitCode: 0, transportValid: true, stopped: false });
    await new Promise((done) => (paused = done));
    return { result: { ok: false, message: 'Paused.', summary: { app_update: 1, pace_wait_seconds: 900 } }, catalog: null, exitCode: 1, transportValid: true, stopped: false };
  };
  const catalog = { profiles: [{ id: 1, username: 'fixture_profile' }], recovery: job, saved_runs: [], can_save_current: true, cooldown_readiness: 'ready' };
  a.state.makeWay = () => asked++;
  const updater = { ended: [], connected() {}, view() {}, consider: () => ['starting', 'working'].includes(a.controller.state.run.phase) && a.controller.makeWay() };
  backend = new EngineBackend({ own: new Own(), settings, updater });
  backend.host = { setHandsOn() {}, controller: a.controller };
  await a.controller.initialize();
  await a.time.advance(2_000);
  assert.ok((await backend.command({ type: 'resume' })).ok);
  await a.time.advance(3 * minute);
  for (let i = 0; i < 20; i++) await a.time.idle();
  assert.equal(asked, 1);
  assert.equal(a.controller.state.activity.filter(({ message }) => message.includes('app_update')).length, 1);
  paused();
  await a.time.advance(minute);
  assert.equal(a.controller.state.run.waitReason, 'app_update');
  await a.controller.close();
  end({ backend, time: a.time });
});

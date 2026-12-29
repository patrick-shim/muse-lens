/** The real controller with an engine, a page and a clock that only the test moves. */
import assert from 'node:assert/strict';
import { after, before } from 'node:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { EventEmitter } from 'node:events';
import { build } from 'esbuild';
import { desktop, system } from './system.mjs';

const here = fileURLToPath(import.meta.url);
const key = `muselens-pace-test-${randomUUID()}`;
export const minute = 60_000;
export const hour = 60 * minute;
export const job = {
  profile_username: 'fixture_profile',
  campaign_id: '11111111-1111-4111-8111-111111111111',
  job_id: '22222222-2222-4222-8222-222222222222',
  disposition: 'resumable',
};
export const everyProfile = { ...job, profile_username: null };
const stubs = {
  electron: `
    export const nativeTheme = { themeSource: 'system' };
    export const powerMonitor = { on() {}, removeListener() {} };
    export const safeStorage = { isEncryptionAvailable: () => false };
    export const dialog = {}, shell = {};
    export class WebContentsView {}`,
  '../engine/engine': `
    export class NativeProcessorHost {}
    export class EngineHost {
      busy = false;
      constructor(options) { this.options = options; }
      async run(mode, _bootstrap, input) {
        this.busy = true;
        try { return await globalThis[Symbol.for(${JSON.stringify(key)})].run(mode, input, this); }
        finally { this.busy = false; }
      }
      makeWay() { globalThis[Symbol.for(${JSON.stringify(key)})].makeWay?.(); return true; }
      async stop() { (globalThis[Symbol.for(${JSON.stringify(key)})].stops ??= []).push(this.options); }
    }`,
};
// Whoever keeps the files, here they are only remembered.
const kept = {
  directory() {},
  check() {},
  read: (path) => JSON.parse(globalThis[Symbol.for(key)].files.get(path) ?? 'null'),
  write: (path, value) => {
    globalThis[Symbol.for(key)].files.set(path, JSON.stringify(value));
  },
};
let directory;
export let Controller, PaceFacts, paceWait, savedWait;
let ClientFault;

before(async () => {
  directory = await mkdtemp(join(tmpdir(), 'muselens-pace-test-'));
  const outfile = join(directory, 'pace.mjs');
  await build({
    stdin: {
      contents:
        "export { Controller } from './src/host/controller/controller.ts'; export * from './src/host/instagram/pace.ts'; export { ClientFault } from './src/host/base/protocol.ts';",
      resolveDir: desktop,
      loader: 'ts',
    },
    outfile,
    bundle: true,
    platform: 'node',
    format: 'esm',
    logLevel: 'silent',
    plugins: [
      {
        name: 'pace-stubs',
        setup(plugin) {
          plugin.onResolve({ filter: /^(electron|\.\.\/engine\/engine)$/ }, (args) => ({
            path: args.path,
            namespace: 'pace-test',
          }));
          plugin.onLoad({ filter: /.*/, namespace: 'pace-test' }, (args) => ({
            contents: stubs[args.path],
            loader: 'js',
          }));
        },
      },
    ],
  });
  ({ Controller, PaceFacts, paceWait, savedWait, ClientFault } = await import(pathToFileURL(outfile).href));
});
after(async () => {
  delete globalThis[Symbol.for(key)];
  await rm(directory, { recursive: true });
});

/** Time that only the test moves. Short timers of the controller stay real. */
export function clock(t) {
  let wall = Date.now();
  let up = 0;
  const timers = new Map();
  /** The real ones that did not end yet. */
  const short = new Set();
  const { setTimeout: schedule, clearTimeout: cancel } = globalThis;
  t.mock.method(Date, 'now', () => wall);
  t.mock.method(process, 'uptime', () => up / 1000);
  t.mock.method(globalThis, 'setTimeout', (run, wait, ...args) => {
    if (wait < 1_000) {
      const token = schedule(() => (short.delete(token), run(...args)), wait);
      short.add(token);
      return token;
    }
    const token = { unref() {} };
    timers.set(token, { at: up + wait, run: () => run(...args) });
    return token;
  });
  t.mock.method(globalThis, 'clearTimeout', (token) => {
    if (timers.delete(token)) return;
    short.delete(token);
    cancel(token);
  });
  t.mock.method(globalThis, 'setInterval', (run, every) => {
    const token = { unref() {} };
    const next = () => timers.set(token, { at: up + every, every, run: () => (next(), run()) });
    next();
    return token;
  });
  t.mock.method(globalThis, 'clearInterval', (token) => void timers.delete(token));
  const idle = () => new Promise((done) => schedule(done, 15));
  return {
    idle,
    async advance(ms) {
      for (const end = up + ms; ; ) {
        // A mock remembers every call of it, and a long test makes millions.
        for (const mocked of [Date.now, process.uptime, setTimeout, clearTimeout]) mocked.mock.resetCalls();
        const next = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
        const step = Math.min(end, Math.max(up, next?.[1].at ?? end)) - up;
        up += step;
        wall += step;
        if (!next || next[1].at > up) break;
        timers.delete(next[0]);
        next[1].run();
        // What happens every second mostly changes nothing.
        if (next[1].every) await new Promise((done) => setImmediate(done));
        if (!next[1].every || short.size) await idle();
      }
    },
    /** The wall clock goes on, the others do not. */
    sleep(ms) {
      wall += ms;
    },
    /** It was wrong, by the hand of the owner or before the network told the time. */
    putBack(ms) {
      wall -= ms;
    },
    waits: () => timers.size,
    /** The app is gone, with everything that it had planned. */
    ends: () => timers.clear(),
  };
}

export const paused = (reason, seconds, more = {}) => ({
  [reason]: 1,
  ...(seconds === undefined ? {} : { pace_wait_seconds: seconds }),
  ...more,
});

/** A run that ended only because of this. */
export const lost = (situation) => ({ outcome: { result: { ok: false, message: 'It was lost.', summary: {}, situation } } });

/** `dies`: so many looks at the server end with a broken engine. `loads`: so many runs find the page at work. */
export function app(t, { current = job, results = [], files = new Map(), publish = () => {} } = {}) {
  const time = t.time ?? (t.time = clock(t));
  const state = { files, current, results, calls: [], told: [], offline: false, noInternet: false, dies: 0, loads: 0 };
  state.run = async (mode, input, host) => {
    state.calls.push(mode === 'run' ? input : mode);
    if (['profiles', 'check'].includes(mode) && state.dies) {
      state.dies--;
      const result = { ok: false, message: 'It broke down.', summary: {}, situation: 'engine_ended' };
      return { result, catalog: null, exitCode: null, transportValid: false, stopped: false };
    }
    if (mode === 'check') {
      const result = { ok: !state.offline, message: 'Checked.', summary: {}, ...(state.offline ? { situation: 'server_lost' } : {}) };
      return { result, catalog: null, exitCode: state.offline ? 1 : 0, transportValid: true, stopped: false };
    }
    if (mode === 'profiles') {
      const catalog = {
        profiles: state.offline ? [] : [{ id: 1, username: 'fixture_profile' }],
        recovery: state.current,
        saved_runs: [],
        can_save_current: !state.offline && state.current !== null,
        cooldown_readiness: state.offline
          ? 'temporarily_unverified'
          : state.current?.disposition === 'resumable'
            ? 'ready'
            : 'blocked',
      };
      host.options.catalog(catalog);
      return {
        result: { ok: !state.offline, message: 'Catalog.', summary: {} },
        catalog,
        exitCode: state.offline ? 1 : 0,
        transportValid: true,
        stopped: false,
      };
    }
    if (state.offline) return { ...lost('server_lost').outcome, catalog: null, exitCode: 1, transportValid: true, stopped: false };
    if (state.noInternet) return { ...lost('network_away').outcome, catalog: null, exitCode: 1, transportValid: true, stopped: false };
    const next = state.results.shift();
    // The server keeps no job of work that is done.
    if (next === null) state.current = null;
    if (next === undefined) throw new Error('No run was expected');
    const { outcome = {}, ...summary } = next ?? {};
    return {
      result: { ok: next === null, message: 'The engine said so.', summary },
      catalog: null,
      exitCode: next === null ? 0 : 1,
      transportValid: true,
      stopped: false,
      ...outcome,
    };
  };
  globalThis[Symbol.for(key)] = state;
  const page = () => {
    let gone = false;
    return Object.assign(new EventEmitter(), {
      isDestroyed: () => gone,
      isFocused: () => false,
      end() {
        gone = true;
        this.emit('destroyed');
      },
    });
  };
  const contents = page();
  const browser = {
    contents,
    quarantined: false,
    rateLimitResponse: () => null,
    beginInvocation() {
      if (!state.loads) return;
      state.loads--;
      throw new ClientFault('busy');
    },
    /** Another page takes the place of this one, as the real browser does it. */
    renew() {
      this.contents.end();
      this.contents = page();
    },
    online: async () => !state.noInternet,
    async endInvocation() {},
    async navigate() {},
    async back() {},
    paceFacts: async () => '{}',
    lastSlowDown: null,
  };
  const window = Object.assign(new EventEmitter(), {
    isMinimized: () => false,
    isMaximized: () => false,
    isFocused: () => false,
    isDestroyed: () => false,
  });
  const storage = {
    files: kept,
    operations: '/operations',
    load: () => ({
      settings: { extensiveTracing: false },
      selectedProfile: '',
      bootstrap: here,
    }),
    save() {},
  };
  const controller = new Controller(
    window,
    browser,
    { ...system, files: kept },
    storage,
    { engine: here, processor: here, resources: directory },
    (next) => {
      state.told.push(structuredClone(next));
      publish(next);
    },
  );
  const settle = async () => {
    for (let quiet = 0; quiet < 3; quiet = controller.busy ? 0 : quiet + 1) await time.idle();
  };
  return {
    controller,
    state,
    time,
    browser,
    contents,
    settle,
    kept: () => JSON.parse(files.get(join('/operations', 'desktop-state.json')) ?? '{}').wait,
    runs: () => state.calls.filter((call) => typeof call === 'object'),
    async open() {
      await controller.initialize();
      await settle();
    },
    async resume() {
      const reply = await controller.execute({ type: 'resume' });
      assert.equal(reply.ok, true, reply.message);
      await settle();
    },
    left: () => Date.parse(controller.state.run.retryAt) - Date.now(),
  };
}
export const again = (current) => ({
  campaignId: current.campaign_id,
  ...(current.profile_username ? { profile: current.profile_username } : {}),
  expectedJobId: current.job_id,
});

/** Always the same numbers for the same seed, so a failure can be repeated. */
export function chance(seed) {
  let state = seed;
  return (below) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % below;
  };
}

/** What can happen at any time, to the app, the computer or the server. */
export const HAPPENS = {
  close: (a) => a.controller.close(),
  // Without a word to anybody.
  kill: (a) => void (a.controller.closing = true),
  serverAway: (a) => void (a.state.offline = true),
  serverBack: (a) => void (a.state.offline = false),
  engineDies: (a) => void (a.state.dies = 1),
  pageLoads: (a) => void (a.state.loads = 1),
  pageRenewed: (a) => a.browser.renew(),
  computerSleeps: (a, below) => a.time.sleep(below(60) * minute),
  clockPutForward: (a, below) => a.time.sleep(below(48) * hour),
  clockPutBack: (a, below) => a.time.putBack(below(48) * hour),
  timePasses: (a, below) => a.time.advance(below(20) * minute),
};

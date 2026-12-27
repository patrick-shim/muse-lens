import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import {
  chmod,
  lstat,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  realpath,
  rm,
  writeFile,
} from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { EventEmitter } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { build } from 'esbuild';
import { assertPrivate, files, startsScripts, system } from './system.mjs';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-controller-test-${randomUUID()}`;
let harness;
let Controller,
  check,
  emptyState,
  Storage,
  runDetail,
  claimWaitMessage;
const writePrivate = files.write, readPrivate = files.read;
const parseCommand = (value) => check(value, system.captionCommand);
const electron = {
  openExternal: async () => {},
};
const profiles = [
  { id: 1, username: 'zeta_profile' },
  { id: 2, username: 'alpha_profile' },
];
const recovery = {
  profile_username: 'alpha_profile',
  campaign_id: '11111111-1111-4111-8111-111111111111',
  job_id: '22222222-2222-4222-8222-222222222222',
  disposition: 'resumable',
};
const preservedProgress = {
  profile: 'alpha_profile',
  phase: 'needs_attention',
  profile_total: 3,
  discovered: 3,
  scope_total: 3,
  coverage_closed: true,
  unresolved_count: 0,
  history_terminal: 0,
  posts_processed: 1,
  posts_deferred: 1,
  human: 2,
  uncertain: 0,
  non_human: 0,
  analysis_disabled: 0,
  analysis_errors: 0,
  saved: 2,
  filtered: 0,
  pending: 0,
  failed: 0,
};
const catalog = (current = null, saved = []) => ({
  profiles,
  recovery: current,
  saved_runs: saved,
  can_save_current: current !== null,
  cooldown_readiness:
    current?.disposition === 'resumable' && current.job_id && current.profile_username
      ? 'ready'
      : 'blocked',
});
function deferred() {
  let resolve;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

before(async () => {
  const parent = process.env['MUSELENS_CONTROLLER_TEST_ROOT'] ?? homedir();
  if (process.env['MUSELENS_CONTROLLER_TEST_ROOT'])
    await mkdir(parent, { mode: 0o700, recursive: true });
  harness = await realpath(await mkdtemp(join(parent, 'muselens-controller-test-')));
  await chmod(harness, 0o700);
  globalThis[Symbol.for(stubKey)] = electron;
  const outfile = join(harness, 'controller.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents:
        "export { Controller, command as check } from './src/host/controller.ts'; export { emptyState } from './src/host/contracts.ts'; export { Storage } from './src/host/storage.ts'; export { runDetail, claimWaitMessage } from './src/host/run-presentation.ts';",
      resolveDir: sourceRoot,
      sourcefile: 'controller-test-entry.ts',
      loader: 'ts',
    },
    outfile,
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    logLevel: 'silent',
    plugins: [
      startsScripts,
      {
        name: 'scoped-controller-electron-stub',
        setup(plugin) {
          plugin.onResolve({ filter: /^electron$/ }, () => ({
            path: 'electron',
            namespace: 'controller-test',
          }));
          plugin.onLoad({ filter: /.*/, namespace: 'controller-test' }, () => ({
            loader: 'js',
            contents: `
        const scoped = globalThis[Symbol.for(${JSON.stringify(stubKey)})];
        export const nativeTheme = { themeSource: 'system' };
        export const powerMonitor = { on() {}, removeListener() {} };
        export const safeStorage = { isEncryptionAvailable: () => false };
        export const dialog = {}, screen = {};
        export const shell = { openExternal: (...args) => scoped.openExternal(...args) };
        export class WebContentsView { constructor() { throw new Error('Unexpected real browser construction in controller fixture'); } }
      `,
          }));
        },
      },
    ],
  });
  assert.equal(compiled.warnings.length, 0);
  ({
    Controller,
    check,
    emptyState,
    Storage,
    runDetail,
    claimWaitMessage,
  } = await import(pathToFileURL(outfile).href));
});

test('tracing commands are closed and first-launch capture is off', () => {
  const state = emptyState();
  assert.equal(state.preferences.extensiveTracing, false);
  assert.deepEqual(state.tracing, {
    enabled: false,
    state: 'off',
    storedBytes: 0,
    limitBytes: 16 * 1024 * 1024,
    droppedEvents: 0,
    writtenEvents: 0,
  });
  assert.deepEqual(parseCommand({ type: 'preferences', changes: { extensiveTracing: true } }), {
    type: 'preferences',
    changes: { extensiveTracing: true },
  });
  for (const invalid of [
    { type: 'preferences', changes: { extensiveTracing: 'true' } },
    { type: 'preferences', changes: { extensiveTracing: undefined } },
    { type: 'preferences', changes: { extensiveTracing: null } },
  ])
    assert.throws(() => parseCommand(invalid), { code: 'protocol' });
});

after(async () => {
  delete globalThis[Symbol.for(stubKey)];
  if (harness) {
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(readFile(join(harness, 'controller.bundle.mjs')), { code: 'ENOENT' });
  }
});

async function settled(controller) {
  const deadline = performance.now() + 20_000;
  while (controller.busy) {
    if (performance.now() > deadline) assert.fail('The owned controller operation did not settle');
    await delay(10);
  }
}

async function fixture({
  selectedProfile = '',
  current = null,
  saved = [],
  presentation = false,
  load,
  handle,
  tracingUnavailable = false,
  publishFailure = false,
  runResults = [],
  recoveryOnRun = null,
  rateLimitResponse = null,
} = {}) {
  const root = await realpath(await mkdtemp(join(harness, 'fixture-')));
  await chmod(root, 0o700);
  const storage = new Storage(root, files);
  await mkdir(dirname(storage.bootstrapDefault), { recursive: true, mode: 0o700 });
  storage.save({
    settings: {
      extensiveTracing: false,
      theme: 'system',
      layout: 'automatic',
      motion: 'system',
    },
    selectedProfile,
    bootstrap: storage.bootstrapDefault,
  });
  writePrivate(join(root, 'catalog.json'), catalog(current, saved));
  if (presentation)
    writePrivate(
      join(storage.operations, 'desktop-state.json'),
      {
        format: 1,
        current,
        saved,
        progress: preservedProgress,
        progressCampaignId: current.campaign_id,
        phase: 'needs_attention',
      },
      16384,
    );
  const script = `#!${process.execPath}
import { createInterface } from 'node:readline';
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
const mode = process.argv[2], catalogFile = new URL('./catalog.json', import.meta.url);
const invocations = new URL('./invocations.txt',import.meta.url);
const runResults = ${JSON.stringify(runResults)}, recoveryOnRun = ${JSON.stringify(recoveryOnRun)};
const send = value => process.stdout.write(JSON.stringify(value)+'\\n');
const finish = value => process.stdout.write(JSON.stringify(value)+'\\n',()=>process.exit(value.ok?0:1));
const held = (gate, action) => {
  if(!gate){action();return;}
  const path=new URL('./'+gate,import.meta.url);
  const timer=setInterval(()=>{if(existsSync(path)){clearInterval(timer);action();}},10);
};
const input=createInterface({input:process.stdin});
input.once('line',()=>{
  appendFileSync(invocations,mode+'\\n');
  if(mode==='profiles'){
    const { fixtureFailure, fixtureGate, ...catalog }=JSON.parse(readFileSync(catalogFile,'utf8'));
    held(fixtureGate,()=>{
      send({v:1,type:'profiles',...catalog});finish({v:1,type:'result',ok:!fixtureFailure,message:'Fixture catalog result.',summary:fixtureFailure?{}:{profiles:catalog.profiles.length}});
    });
  }else if(mode==='run'&&runResults.length){
    const index=readFileSync(invocations,'utf8').split('\\n').filter(x=>x==='run').length-1;
    appendFileSync(new URL('./run-arguments.jsonl',import.meta.url),JSON.stringify(process.argv.slice(3))+'\\n');
    const catalog=JSON.parse(readFileSync(catalogFile,'utf8'));
    if(index===0&&recoveryOnRun){
      catalog.recovery=recoveryOnRun;catalog.can_save_current=true;catalog.cooldown_readiness=recoveryOnRun.profile_username&&recoveryOnRun.job_id?'ready':'blocked';
      writeFileSync(catalogFile,JSON.stringify(catalog));
    }
    const item=runResults[index], summary=item?.fixtureGate||item?.fixtureBegin?item.summary:item;
    const publish=()=>held(item?.fixtureGate,()=>finish({v:1,type:'result',ok:summary===null,message:summary===null?'Fixture completed.':'Fixture limited.',summary:summary??{}}));
    if(item?.fixtureBegin){
      input.once('line',line=>{
        const reply=JSON.parse(line), ready=item.fixtureBegin==='ready';
        if(reply.type!=='response'||reply.id!==1||reply.ok!==ready||(ready&&reply.result!=='ready'))throw Error('Unexpected fixture browser reply');
        publish();
      });
      send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'alpha_profile'},timeout:1});
    }else publish();
  }else if(mode==='save-run'){
    const catalog=JSON.parse(readFileSync(catalogFile,'utf8'));
    const expected=process.argv[process.argv.indexOf('--expected-campaign-id')+1];
    if(!catalog.recovery||catalog.recovery.campaign_id!==expected){finish({v:1,type:'result',ok:false,message:'Fixture identity refused.',summary:{}});return;}
    catalog.saved_runs.push(catalog.recovery);catalog.recovery=null;catalog.can_save_current=false;catalog.cooldown_readiness='blocked';
    writeFileSync(catalogFile,JSON.stringify(catalog));finish({v:1,type:'result',ok:true,message:'Run saved for later.',summary:{saved_runs:catalog.saved_runs.length}});
  }else finish({v:1,type:'result',ok:false,message:'Unexpected fixture engine mode.',summary:{}});
});
`;
  const engine = join(root, 'engine.mjs');
  await writeFile(engine, script, { mode: 0o700 });
  const processor = join(root, 'processor.mjs');
  await writeFile(processor, `#!${process.execPath}\nprocess.exit(1);\n`, { mode: 0o700 });
  await writeFile(
    join(root, 'trace-contract.json'),
    await readFile(join(sourceRoot, '../mac/Resources/trace-contract.json')),
    { mode: 0o600 },
  );
  if (tracingUnavailable)
    await writeFile(join(storage.operations, 'tracing'), 'Owned fixture blocks trace storage.\n', {
      mode: 0o600,
    });
  const calls = { begins: 0, ends: 0, navigations: [] };
  let browserFocused = false;
  const contents = Object.assign(new EventEmitter(), {
    isDestroyed: () => false,
    isFocused: () => browserFocused,
  });
  const browser = {
    contents,
    quarantined: false,
    rateLimitResponse: () => rateLimitResponse,
    beginInvocation() {
      calls.begins++;
    },
    async endInvocation() {
      calls.ends++;
    },
    async handle(...args) {
      if (handle) return handle(...args);
      throw new Error('No native browser request belongs to this fixture');
    },
    async navigate(address) {
      calls.navigations.push(address);
      await load?.(address);
    },
  };
  let focused = false;
  const window = Object.assign(new EventEmitter(), {
    isMinimized: () => true,
    isMaximized: () => false,
    isFocused: () => focused,
    isDestroyed: () => false,
  });
  const snapshots = [];
  const controller = new Controller(
    window,
    browser,
    system,
    storage,
    { engine, processor, resources: root },
    (state) => {
      snapshots.push(state);
      if (publishFailure) throw new Error('Fixture renderer unavailable');
    },
  );
  // Connected only now, so that nothing starts before the test asks for it.
  await controller.initialize();
  await writeFile(storage.bootstrapDefault, '# Isolated fake-engine configuration only.\n', {
    mode: 0o600,
  });
  const refresh = async () => {
    assert.equal((await controller.execute({ type: 'refresh-profiles' })).ok, true);
    await settled(controller);
    assert.equal(controller.state.connection.phase, 'ready');
  };
  const invocations = async () => {
    try {
      return (await readFile(join(root, 'invocations.txt'), 'utf8')).trim().split('\n');
    } catch (error) {
      if (error.code === 'ENOENT') return [];
      throw error;
    }
  };
  return {
    root,
    storage,
    controller,
    window,
    calls,
    snapshots,
    refresh,
    invocations,
    setFocused(value) {
      focused = value;
    },
    setBrowserFocused(value) {
      browserFocused = value;
    },
    async runArguments() {
      return (await readFile(join(root, 'run-arguments.jsonl'), 'utf8'))
        .trim()
        .split('\n')
        .map(JSON.parse);
    },
    async close() {
      await controller.close();
      await rm(root, { recursive: true, force: false });
      await assert.rejects(readFile(engine), { code: 'ENOENT' });
    },
  };
}

test('tracing changes stay independent of active work and preserved recovery', async () => {
  const held = deferred();
  const saved = [
    {
      ...recovery,
      campaign_id: '33333333-3333-4333-8333-333333333333',
      job_id: '44444444-4444-4444-8444-444444444444',
    },
  ];
  const f = await fixture({
    current: recovery,
    saved,
    presentation: true,
    load: () => held.promise,
    publishFailure: true,
  });
  try {
    const presentation = await readFile(join(f.storage.operations, 'desktop-state.json'));
    const bootstrap = await readFile(f.storage.bootstrapDefault);
    await f.controller.execute({ type: 'navigate', address: 'alpha_profile' });
    await delay(10);
    assert.equal(f.controller.busy, true);
    f.controller.state.run.phase = 'working';
    f.controller.state.run.message = 'Fixture owned work remains primary';
    const primary = structuredClone(f.controller.state.run);
    const preserved = structuredClone(f.controller.state.recovery);
    assert.deepEqual(preserved, {
      current: { ...recovery, disposition: 'needs_attention' },
      saved: saved.map((item) => ({ ...item, disposition: 'needs_attention' })),
      canSave: false,
    });
    const activity = structuredClone(f.controller.state.activity);
    const browserCalls = structuredClone(f.calls);
    assert.equal(
      (await f.controller.execute({ type: 'preferences', changes: { extensiveTracing: true } })).ok,
      true,
    );
    assert.equal(f.controller.state.tracing.enabled, true);
    assert.equal(f.controller.state.tracing.state, 'recording');
    f.controller.trace({
      v: 1,
      type: 'trace',
      stage: 'carousel',
      event: 'decision',
      level: 'warning',
      context: {
        campaign_id: recovery.campaign_id,
        job_id: recovery.job_id,
        shortcode: 'FixturePost',
      },
      facts: { phase: 'carousel_next', reason: 'unchanged_slide', outcome: 'deferred' },
    });
    assert.equal(
      (await f.controller.execute({ type: 'preferences', changes: { extensiveTracing: false } }))
        .ok,
      true,
    );
    assert.equal(f.controller.state.tracing.enabled, false);
    assert.equal(f.controller.state.tracing.state, 'off');
    assert(f.controller.state.tracing.storedBytes > 0, 'Off must retain diagnostic history');
    assert(f.controller.state.tracing.writtenEvents > 0);
    const beforeOff = structuredClone(f.controller.state.tracing);
    f.controller.trace({
      v: 1,
      type: 'trace',
      stage: 'browser',
      event: 'end',
      level: 'info',
      context: {},
      facts: {},
    });
    assert.deepEqual(
      f.controller.state.tracing,
      beforeOff,
      'Off must not collect additional events',
    );
    assert.equal(f.controller.busy, true);
    assert.deepEqual(f.controller.state.run, primary);
    assert.deepEqual(f.controller.state.recovery, preserved);
    assert.deepEqual(f.controller.state.activity, activity);
    assert.deepEqual(f.calls, browserCalls);
    assert.equal(f.storage.load().settings.extensiveTracing, false);
    await delay(60);
    assert(f.snapshots.length > 0, 'The failed renderer publication must actually be exercised');
    assert.deepEqual(f.controller.state.run, primary);
    assert.deepEqual(
      await readFile(join(f.storage.operations, 'desktop-state.json')),
      presentation,
    );
    assert.deepEqual(await readFile(f.storage.bootstrapDefault), bootstrap);
    assert.deepEqual(await f.invocations(), []);
  } finally {
    held.resolve();
    await settled(f.controller);
    await f.close();
  }
});

function cooldownClock(t) {
  const hour = 60 * 60 * 1000;
  let now = Date.now();
  let elapsed = 0;
  const timers = new Map();
  const schedule = globalThis.setTimeout;
  const cancel = globalThis.clearTimeout;
  t.mock.method(Date, 'now', () => now);
  t.mock.method(process, 'uptime', () => elapsed / 1000);
  t.mock.method(globalThis, 'setTimeout', (fn, wait, ...args) => {
    if (wait < 30_000) return schedule(fn, wait, ...args);
    const token = {};
    timers.set(token, { at: elapsed + wait, run: () => fn(...args) });
    return token;
  });
  t.mock.method(globalThis, 'clearTimeout', (token) => {
    if (!timers.delete(token)) cancel(token);
  });
  return {
    hour,
    advance(ms) {
      now += ms;
      elapsed += ms;
      for (const [token, timer] of [...timers]) {
        if (timer.at > elapsed || !timers.delete(token)) continue;
        timer.run();
      }
    },
    jumpWall(ms) {
      now += ms;
    },
    waits: () => [...timers.values()].map((timer) => timer.at - elapsed),
  };
}

const rateLimited = { rate_limit_page_notice: 1 };
const preclaimWait = { preclaim_wait: 1 };

test('rate limit evidence identifies the source and applies a verified Retry-After without shortening the minimum', async (t) => {
  const clock = cooldownClock(t);
  const longer = Date.now() + 9 * clock.hour;
  const shorter = Date.now() + clock.hour;
  for (const scenario of [
    {
      summary: { rate_limit_browser_response: 1 },
      response: { source: 'network', retryAfterAt: longer },
      delay: 9,
      message: /Instagram returned HTTP 429 over the network.*Retry-After.*sets the resume time/,
    },
    {
      summary: { rate_limit_browser_response: 1 },
      response: { source: 'cache', retryAfterAt: longer },
      delay: 8,
      message: /cached Instagram HTTP 429.*MuseLens applied its 8-hour cooldown/,
    },
    {
      summary: { rate_limit_browser_response: 1 },
      response: { source: 'unknown' },
      delay: 8,
      message: /Response source unverified.*MuseLens applied its 8-hour cooldown/,
    },
    {
      summary: { rate_limit_browser_response: 1 },
      delay: 8,
      message: /page reported HTTP 429.*could not verify the current request.*MuseLens applied/,
    },
    {
      summary: { rate_limit_page_notice: 1 },
      response: { source: 'network', retryAfterAt: longer },
      delay: 8,
      message: /Instagram displayed a rate-limit notice.*MuseLens applied its 8-hour cooldown/,
    },
    {
      summary: { rate_limit_photo: 1, retry_after_at_ms: shorter },
      delay: 8,
      message: /photo host returned HTTP 429.*Retry-After.*8-hour minimum/,
    },
    {
      summary: { rate_limit_server: 1 },
      response: { source: 'network', retryAfterAt: longer },
      delay: null,
      message: /The MuseLens server returned HTTP 429/,
    },
    {
      summary: { rate_limited: 1 },
      delay: null,
      message: /possible rate limit.*Response source unverified/,
    },
  ]) {
    const f = await fixture({
      current: recovery,
      runResults: [scenario.summary],
      rateLimitResponse: scenario.response,
    });
    try {
      await f.refresh();
      assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
      await settled(f.controller);
      assert.match(f.controller.state.run.message, scenario.message);
      assert.equal(
        f.controller.state.activity.filter((entry) => scenario.message.test(entry.message)).length,
        1,
      );
      assert(!f.controller.state.activity.some((entry) => entry.message === 'Fixture limited.'));
      if (scenario.delay === null) {
        assert.equal(f.controller.state.run.retryAt, undefined);
        assert.deepEqual(clock.waits(), []);
      } else {
        assert.equal(
          Date.parse(f.controller.state.run.retryAt) - Date.now(),
          scenario.delay * clock.hour,
        );
      }
    } finally {
      await f.close();
    }
  }
});

test('rate limit cooldown reclaims the exact same new single-profile job after authenticated refresh', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({
    selectedProfile: recovery.profile_username,
    runResults: [rateLimited, null],
    recoveryOnRun: recovery,
  });
  try {
    await f.refresh();
    assert.equal((await f.controller.execute({ type: 'start' })).ok, true);
    await settled(f.controller);
    assert.equal(f.controller.state.run.phase, 'paused');
    assert.equal(Date.parse(f.controller.state.run.retryAt) - Date.now(), 8 * clock.hour);
    assert.equal((await f.controller.execute({ type: 'resume' })).ok, false);
    clock.advance(8 * clock.hour - 1);
    assert.equal(f.calls.begins, 1);
    f.setFocused(true);
    f.setBrowserFocused(true);
    clock.advance(1);
    assert.deepEqual(await f.invocations(), ['profiles', 'run', 'profiles']);
    f.setBrowserFocused(false);
    clock.advance(30_000);
    await settled(f.controller);
    assert.deepEqual(await f.invocations(), ['profiles', 'run', 'profiles', 'profiles', 'run', 'profiles']);
    const [start, resume] = await f.runArguments();
    assert.deepEqual(start.slice(2), ['--profile', recovery.profile_username]);
    assert.deepEqual(resume.slice(2), [
      '--profile',
      recovery.profile_username,
      '--campaign-id',
      recovery.campaign_id,
      '--expected-job-id',
      recovery.job_id,
    ]);
    assert.equal(f.controller.state.run.phase, 'completed');
    assert.equal(f.controller.state.run.retryAt, undefined);
    assert.deepEqual(clock.waits(), []);
  } finally {
    await f.close();
  }
});

test('cooldown tolerates an initial transport fallback and Saved capacity without claiming early after a wall jump', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({ current: recovery, runResults: [rateLimited, null] });
  const catalogPath = join(f.root, 'catalog.json');
  try {
    await f.refresh();
    writePrivate(catalogPath, {
      ...catalog({ ...recovery, disposition: 'needs_attention' }),
      profiles: [],
      can_save_current: false,
      cooldown_readiness: 'temporarily_unverified',
      fixtureFailure: true,
    });
    assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
    await settled(f.controller);
    const dueAt = f.controller.state.run.retryAt;
    assert.equal(Date.parse(dueAt) - Date.now(), 8 * clock.hour);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    const saved = Array.from({ length: 32 }, () => ({ ...recovery, campaign_id: randomUUID() }));
    writePrivate(catalogPath, { ...catalog(recovery, saved), can_save_current: false });
    clock.jumpWall(30 * clock.hour);
    clock.advance(clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.calls.begins, 1);
    assert.equal(f.controller.state.recovery.canSave, false);
    assert.equal(f.controller.state.recovery.saved.length, 32);
    assert.equal(f.controller.state.run.retryAt, dueAt);
    assert.deepEqual(clock.waits(), [8 * clock.hour - clock.hour / 4]);
    clock.advance(8 * clock.hour - clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.controller.state.run.phase, 'completed');
    assert.deepEqual((await f.runArguments())[1].slice(2), [
      '--profile',
      recovery.profile_username,
      '--campaign-id',
      recovery.campaign_id,
      '--expected-job-id',
      recovery.job_id,
    ]);
    assert.deepEqual(clock.waits(), []);
  } finally {
    await f.close();
  }
});

test('cooldown waits beyond the readiness window when a ready browser still has focus', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({ current: recovery, runResults: [rateLimited, null] });
  const catalogPath = join(f.root, 'catalog.json');
  try {
    await f.refresh();
    await f.controller.execute({ type: 'resume' });
    await settled(f.controller);
    const dueAt = f.controller.state.run.retryAt;
    writePrivate(catalogPath, { ...catalog(recovery), cooldown_readiness: 'pending_processing' });
    clock.advance(8 * clock.hour);
    await settled(f.controller);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    f.setFocused(true);
    f.setBrowserFocused(true);
    writePrivate(catalogPath, catalog(recovery));
    await f.refresh();
    clock.advance(9 * clock.hour);
    assert.equal(f.calls.begins, 1);
    assert.equal(f.controller.state.run.retryAt, dueAt);
    assert.equal(f.controller.state.run.phase, 'paused');
    assert.deepEqual(clock.waits(), [30_000]);
    writePrivate(catalogPath, { ...catalog(recovery), cooldown_readiness: 'pending_processing' });
    f.setBrowserFocused(false);
    clock.advance(30_000);
    await settled(f.controller);
    assert.equal(f.calls.begins, 1);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    writePrivate(catalogPath, catalog(recovery));
    clock.advance(clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.calls.begins, 2);
    assert.equal(f.controller.state.run.phase, 'completed');
    assert.deepEqual(clock.waits(), []);
  } finally {
    await f.close();
  }
});

test('cooldown retries pending processing and a proved preclaim wait without consuming an attempt', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({
    current: recovery,
    runResults: [rateLimited, preclaimWait, rateLimited],
  });
  const catalogPath = join(f.root, 'catalog.json');
  try {
    await f.refresh();
    await f.controller.execute({ type: 'resume' });
    await settled(f.controller);
    const dueAt = f.controller.state.run.retryAt;
    writePrivate(catalogPath, { ...catalog(recovery), cooldown_readiness: 'pending_processing' });
    clock.advance(8 * clock.hour);
    await settled(f.controller);
    assert.equal(f.calls.begins, 1);
    assert.equal(f.controller.state.run.retryAt, dueAt);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    writePrivate(catalogPath, catalog(recovery));
    clock.advance(clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.calls.begins, 2);
    assert.equal(f.controller.state.run.retryAt, dueAt);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    assert.equal(f.controller.browser.contents.listenerCount('input-event'), 1);
    clock.advance(clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.calls.begins, 3);
    assert.equal(Date.parse(f.controller.state.run.retryAt) - Date.now(), 16 * clock.hour);
    assert.deepEqual(clock.waits(), [16 * clock.hour]);
  } finally {
    await f.close();
  }
});

test('cooldown expires read-only retries and refuses an unproved preclaim result', async (t) => {
  const clock = cooldownClock(t);
  for (const outcome of ['pending', 'late_ready', 'malformed']) {
    const f = await fixture({
      current: recovery,
      runResults: [rateLimited, { ...preclaimWait, rate_limited: 1 }],
    });
    try {
      await f.refresh();
      await f.controller.execute({ type: 'resume' });
      await settled(f.controller);
      if (outcome !== 'malformed')
        writePrivate(join(f.root, 'catalog.json'), {
          ...catalog(recovery),
          cooldown_readiness: 'pending_processing',
        });
      clock.advance(8 * clock.hour);
      await settled(f.controller);
      if (outcome !== 'malformed') {
        assert.deepEqual(clock.waits(), [clock.hour / 4]);
        if (outcome === 'late_ready') {
          const gate = 'release-late-read';
          writePrivate(join(f.root, 'catalog.json'), { ...catalog(recovery), fixtureGate: gate });
          clock.advance(clock.hour / 4);
          clock.advance(8 * clock.hour);
          await writeFile(join(f.root, gate), '', { mode: 0o600 });
          await settled(f.controller);
        } else clock.advance(8 * clock.hour);
        assert.match(f.controller.state.run.message, /Check the connection or pending processing/);
      }
      assert.equal(f.calls.begins, outcome !== 'malformed' ? 1 : 2);
      assert.equal(f.controller.state.run.phase, 'needs_attention');
      assert.equal(f.controller.state.run.retryAt, undefined);
      assert.equal(f.controller.browser.contents.listenerCount('input-event'), 0);
      assert.deepEqual(clock.waits(), []);
    } finally {
      await f.close();
    }
  }
});

test('cooldown refuses a preclaim marker after a managed browser begin request', async (t) => {
  const clock = cooldownClock(t);
  for (const begin of ['ready', 'refused']) {
    let requests = 0;
    const f = await fixture({
      current: recovery,
      runResults: [rateLimited, { fixtureBegin: begin, summary: preclaimWait }],
      handle(request) {
        assert.equal(request.op, 'begin');
        requests++;
        if (begin === 'refused') throw new Error('Fixture rejected begin');
        return 'ready';
      },
    });
    try {
      await f.refresh();
      await f.controller.execute({ type: 'resume' });
      await settled(f.controller);
      clock.advance(8 * clock.hour);
      await settled(f.controller);
      assert.equal(requests, 1);
      assert.equal(f.controller.state.run.phase, 'needs_attention');
      assert.equal(f.controller.state.run.message, 'Fixture limited.');
      assert.equal(f.controller.state.run.retryAt, undefined);
      assert.equal(f.controller.browser.contents.listenerCount('input-event'), 0);
      assert.deepEqual(clock.waits(), []);
    } finally {
      await f.close();
    }
  }
});

test('cooldown browser input cancels a held readiness read or preclaim invocation', async (t) => {
  const clock = cooldownClock(t);
  for (const held of ['catalog', 'preclaim']) {
    const gate = 'release-cooldown-fixture';
    const f = await fixture({
      current: recovery,
      runResults: [rateLimited, { fixtureGate: gate, summary: preclaimWait }],
    });
    try {
      await f.refresh();
      await f.controller.execute({ type: 'resume' });
      await settled(f.controller);
      if (held === 'catalog')
        writePrivate(join(f.root, 'catalog.json'), { ...catalog(recovery), fixtureGate: gate });
      clock.advance(8 * clock.hour);
      const invocations = held === 'catalog' ? 4 : 5;
      const deadline = performance.now() + 20_000;
      while ((await f.invocations()).length < invocations) {
        if (performance.now() >= deadline) assert.fail('The held cooldown fixture did not start');
        await delay(10);
      }
      assert.equal(f.controller.browser.contents.listenerCount('input-event'), 1);
      f.controller.browser.contents.emit('input-event', {}, { type: 'mouseDown' });
      assert.equal(f.controller.browser.contents.listenerCount('input-event'), 0);
      await writeFile(join(f.root, gate), '', { mode: 0o600 });
      await settled(f.controller);
      assert.equal(f.controller.state.run.retryAt, undefined);
      assert.equal(f.calls.begins, held === 'catalog' ? 1 : 2);
      if (held === 'preclaim') assert.equal(f.controller.state.run.phase, 'paused');
      assert.deepEqual(clock.waits(), []);
    } finally {
      await f.close();
    }
  }
});

test('repeated Instagram limits back off to 16 and 24 hours, then stop automatic resumes', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({
    current: recovery,
    runResults: [rateLimited, rateLimited, rateLimited, rateLimited],
  });
  try {
    await f.refresh();
    assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
    await settled(f.controller);
    for (const hours of [8, 16, 24]) {
      assert.equal(Date.parse(f.controller.state.run.retryAt) - Date.now(), hours * clock.hour);
      assert.deepEqual(clock.waits(), [hours * clock.hour]);
      clock.advance(hours * clock.hour);
      await settled(f.controller);
    }
    assert.equal(f.controller.state.run.phase, 'needs_attention');
    assert.match(f.controller.state.run.message, /Automatic resume ended/);
    assert.equal(f.controller.state.run.situation, 'gave_up');
    assert.equal(f.controller.state.run.retryAt, undefined);
    assert.equal((await f.runArguments()).length, 4);
    assert.deepEqual(clock.waits(), []);
  } finally {
    await f.close();
  }
});

test('cooldown cancels on Stop, embedded browser input, and a different recovery at the deadline', async (t) => {
  const clock = cooldownClock(t);
  for (const cancel of ['stop', 'input', 'identity']) {
    const f = await fixture({ current: recovery, runResults: [rateLimited] });
    try {
      await f.refresh();
      assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
      await settled(f.controller);
      assert.ok(f.controller.state.run.retryAt);
      if (cancel === 'stop') assert.equal((await f.controller.execute({ type: 'stop' })).ok, true);
      else if (cancel === 'input')
        f.controller.browser.contents.emit('input-event', {}, { type: 'mouseDown' });
      else
        writePrivate(join(f.root, 'catalog.json'), catalog({ ...recovery, job_id: randomUUID() }));
      clock.advance(8 * clock.hour);
      await settled(f.controller);
      assert.equal(f.controller.state.run.retryAt, undefined);
      assert.equal(f.calls.begins, 1);
      assert.deepEqual(clock.waits(), []);
    } finally {
      await f.close();
    }
  }
});

test('all-enabled recovery and unrelated failures never arm the Instagram cooldown', async (t) => {
  const clock = cooldownClock(t);
  for (const [current, summary] of [
    [{ ...recovery, profile_username: null }, rateLimited],
    [recovery, { rate_limited: 1, posts_deferred: 1 }],
    [recovery, {}],
  ]) {
    const f = await fixture({ current, runResults: [summary] });
    try {
      await f.refresh();
      assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
      await settled(f.controller);
      assert.equal(f.controller.state.run.phase, 'needs_attention');
      assert.equal(f.controller.state.run.retryAt, undefined);
      assert.deepEqual(await f.invocations(), ['profiles', 'run', 'profiles']);
      assert.deepEqual(clock.waits(), []);
    } finally {
      await f.close();
    }
  }
});

test('tracing storage failure cannot replace the primary run outcome', async () => {
  const f = await fixture({ current: recovery, presentation: true, tracingUnavailable: true });
  try {
    f.controller.state.run.phase = 'working';
    f.controller.state.run.message = 'Fixture campaign status remains primary';
    const primary = structuredClone(f.controller.state.run);
    const preserved = structuredClone(f.controller.state.recovery);
    const activity = structuredClone(f.controller.state.activity);
    const reply = await f.controller.execute({
      type: 'preferences',
      changes: { extensiveTracing: true },
    });
    assert.equal(reply.ok, false);
    assert.equal(f.controller.state.tracing.state, 'unavailable');
    assert.doesNotThrow(() =>
      f.controller.trace({
        v: 1,
        type: 'trace',
        stage: 'browser',
        event: 'fail',
        level: 'error',
        context: {},
        facts: { reason: 'unavailable' },
      }),
    );
    assert.deepEqual(f.controller.state.run, primary);
    assert.deepEqual(f.controller.state.recovery, preserved);
    assert.deepEqual(f.controller.state.activity, activity);
    assert.deepEqual(await f.invocations(), []);
    assert.deepEqual(f.calls, { begins: 0, ends: 0, navigations: [] });
  } finally {
    await f.close();
  }
});

test(
  'qualified catalog never implicitly chooses or navigates to its first profile',
  { timeout: 12000 },
  async () => {
    for (const [selectedProfile, expected] of [
      ['', ''],
      ['removed_profile', ''],
      ['zeta_profile', 'zeta_profile'],
    ]) {
      const f = await fixture({ selectedProfile });
      try {
        assert.equal(f.controller.state.initialized, true);
        await f.refresh();
        assert.deepEqual(
          f.controller.state.profiles.map((profile) => profile.username),
          ['alpha_profile', 'zeta_profile'],
        );
        assert.equal(f.controller.state.selectedProfile, expected);
        assert.deepEqual(f.calls.navigations, []);
        if (expected === '') {
          assert.equal((await f.controller.execute({ type: 'start' })).ok, false);
          assert.equal(f.calls.begins, 0);
          assert.deepEqual(await f.invocations(), ['profiles']);
        }
        assert.equal(
          (await f.controller.execute({ type: 'select-profile', username: 'alpha_profile' })).ok,
          true,
        );
        await settled(f.controller);
        assert.equal(f.controller.state.selectedProfile, 'alpha_profile');
        // Choosing a profile asks nothing of Instagram.
        assert.deepEqual(f.calls.navigations, []);
      } finally {
        await f.close();
      }
    }
  },
);

test(
  'an opened page owns the browser, refuses Start and keeps close pending until work settles',
  { timeout: 20_000 },
  async () => {
    const entered = deferred(),
      loaded = deferred();
    const f = await fixture({
      selectedProfile: 'alpha_profile',
      load: () => {
        entered.resolve();
        return loaded.promise;
      },
    });
    try {
      await f.refresh();
      await f.controller.execute({ type: 'navigate', address: 'alpha_profile' });
      await entered.promise;
      assert.equal(f.controller.busy, true);
      assert.equal((await f.controller.execute({ type: 'start' })).ok, false);
      assert.equal(f.calls.begins, 0);
      assert.deepEqual(await f.invocations(), ['profiles']);
      let closed = false;
      const closing = f.controller.close().then(() => {
        closed = true;
      });
      await delay(25);
      assert.equal(closed, false);
      loaded.resolve();
      await closing;
      assert.equal(closed, true);
      assert.equal(f.controller.busy, false);
    } finally {
      loaded.resolve();
      await f.close();
    }
  },
);

test(
  'qualified recovery catalog refreshes only its own actionable recovery summary',
  { timeout: 10000 },
  async () => {
    const pending = 'Preserved recovery; checking server availability';
    const cases = [
      ['resumable', 'paused', 'This run is preserved. Choose Resume to continue.'],
      [
        'retryable_failed',
        'needs_attention',
        'This run failed. Choose Review retry to retry this profile.',
      ],
      ['cancelled', 'needs_attention', 'This run was cancelled and cannot resume.'],
      ['needs_attention', 'needs_attention', 'This preserved run is not ready to resume.'],
    ];
    const switchGuidance = 'Choose Save for later, then select a profile and Start a new run.';
    const saved = {
      ...recovery,
      campaign_id: '33333333-3333-4333-8333-333333333333',
      job_id: '44444444-4444-4444-8444-444444444444',
    };
    const fullSaved = Array.from({ length: 256 }, (_, index) => ({
      ...saved,
      campaign_id: `33333333-3333-4333-8333-${String(index + 1).padStart(12, '0')}`,
      job_id: `44444444-4444-4444-8444-${String(index + 1).padStart(12, '0')}`,
    }));
    for (const [disposition, phase, status] of cases) {
      const f = await fixture({ current: recovery, presentation: true });
      try {
        assert.equal(f.controller.state.run.phase, 'paused');
        assert.equal(f.controller.state.run.message, pending);
        const before = structuredClone(f.controller.state.run);
        const verified = { ...recovery, disposition };
        writePrivate(join(f.root, 'catalog.json'), catalog(verified, [saved]));
        await f.refresh();
        assert.deepEqual(f.controller.state.run, {
          ...before,
          phase,
          message: `${status} ${switchGuidance}`,
          ...(disposition === 'cancelled' ? { situation: 'cancelled' } : {}),
        });
        assert.deepEqual(f.controller.state.recovery, {
          current: verified,
          saved: [saved],
          canSave: true,
        });

        // Permission changes refresh an owned summary without launching anything.
        for (const [nextDisposition, nextPhase, nextStatus] of cases) {
          const next = { ...recovery, disposition: nextDisposition };
          for (const [canSave, savedRuns] of [
            [false, [saved]],
            [false, fullSaved],
            [true, [saved]],
          ]) {
            f.controller.engine.options.catalog({
              ...catalog(next, savedRuns),
              can_save_current: canSave,
            });
            assert.equal(f.controller.state.run.phase, nextPhase);
            assert.equal(f.controller.state.run.message.startsWith(`${nextStatus} `), true);
            if (canSave) {
              assert.equal(f.controller.state.run.message, `${nextStatus} ${switchGuidance}`);
            } else if (savedRuns.length === 256) {
              assert.match(f.controller.state.run.message, /Saved runs is full \(256\)/);
            } else {
              assert.match(f.controller.state.run.message, /Save for later is unavailable/);
              assert.doesNotMatch(f.controller.state.run.message, /Saved runs is full/);
            }
            assert.deepEqual(f.controller.state.run.progress, before.progress);
            assert.deepEqual(f.controller.state.recovery, {
              current: next,
              saved: savedRuns,
              canSave,
            });
          }
        }
        for (const invalidRetry of [
          { ...recovery, disposition: 'retryable_failed', job_id: null },
          { ...recovery, disposition: 'retryable_failed', profile_username: null },
        ]) {
          f.controller.engine.options.catalog(catalog(invalidRetry, [saved]));
          assert.equal(f.controller.state.run.phase, 'needs_attention');
          assert.equal(
            f.controller.state.run.message,
            `This run failed and cannot be retried here. ${switchGuidance}`,
          );
        }

        // Native messages can update the same run object; that ends catalog ownership.
        f.controller.state.run.message = 'Keep the genuine native failure';
        f.controller.state.run.updatedAt = '2026-11-03T00:00:02.000Z';
        const nativeFailure = structuredClone(f.controller.state.run);
        f.controller.engine.options.catalog(catalog(recovery, [saved]));
        assert.deepEqual(f.controller.state.run, nativeFailure);

        // A catalog projection cannot erase a meaningful settled/active outcome.
        for (const phase of [
          'paused',
          'needs_attention',
          'failed',
          'starting',
          'working',
          'stopping',
          'completed',
        ]) {
          f.controller.state.run = {
            phase,
            message: 'Keep the genuine campaign outcome',
            startedAt: '2026-11-03T00:00:00.000Z',
            updatedAt: '2026-11-03T00:00:01.000Z',
            progress: preservedProgress,
          };
          const settled = structuredClone(f.controller.state.run);
          f.controller.engine.options.catalog({
            ...catalog({ ...recovery, disposition: 'cancelled' }, fullSaved),
            can_save_current: false,
          });
          assert.deepEqual(f.controller.state.run, settled);
        }
        assert.equal(f.calls.begins, 0);
        assert.deepEqual(f.calls.navigations, []);
        assert.deepEqual(await f.invocations(), ['profiles']);
      } finally {
        await f.close();
      }
    }

    const f = await fixture({ current: recovery, presentation: true });
    try {
      const before = structuredClone({
        run: f.controller.state.run,
        recovery: f.controller.state.recovery,
      });
      writePrivate(
        join(f.root, 'catalog.json'),
        catalog({ ...recovery, disposition: 'unverified' }),
      );
      assert.equal((await f.controller.execute({ type: 'refresh-profiles' })).ok, true);
      await settled(f.controller);
      assert.equal(f.controller.state.connection.phase, 'error');
      assert.deepEqual(
        {
          run: f.controller.state.run,
          recovery: f.controller.state.recovery,
        },
        before,
      );
      assert.equal(f.controller.state.run.message, pending);
      assert.equal(f.calls.begins, 0);
      assert.deepEqual(f.calls.navigations, []);
    } finally {
      await f.close();
    }
  },
);

test(
  'successful Save and qualified empty-current catalog clear stale run phase and progress',
  { timeout: 20_000 },
  async () => {
    const f = await fixture({
      selectedProfile: 'alpha_profile',
      current: recovery,
      presentation: true,
    });
    try {
      await f.refresh();
      assert.equal(f.controller.state.recovery.current.campaign_id, recovery.campaign_id);
      assert.equal(f.controller.state.recovery.canSave, true);
      assert.equal(f.controller.state.run.progress.human, 2);
      assert.equal((await f.controller.execute({ type: 'save-current' })).ok, true);
      await settled(f.controller);
      assert.equal(f.controller.state.recovery.current, null);
      assert.deepEqual(
        f.controller.state.recovery.saved.map((saved) => saved.campaign_id),
        [recovery.campaign_id],
      );
      assert.equal(f.controller.state.run.phase, 'idle');
      assert.equal(f.controller.state.run.progress, null);
      assert.equal(f.calls.begins, 0);
      assert.deepEqual(f.calls.navigations, []);
      assert.deepEqual(await f.invocations(), ['profiles', 'save-run', 'profiles']);
      await f.controller.close();
      const persisted = readPrivate(join(f.storage.operations, 'desktop-state.json'), 16384);
      assert.equal(persisted.current, null);
      assert.equal(persisted.progress, null);
      assert.equal(persisted.phase, 'idle');
    } finally {
      await f.close();
    }
  },
);

test('browser failure facts remain privately durable without replacing primary run or recovery', async () => {
  const original = new Error('private exception must stay private');
  const facts = {
    reason: 'execution_rejected',
    op: 'evaluate',
    requestId: 7,
    generation: 2,
    invocation: 3,
    document: 4,
    documentChanged: false,
    contentsDestroyed: false,
    frameDestroyed: false,
    frameDetached: false,
    loading: true,
    nativeError: null,
    privateExtra: 'private exception must stay private',
  };
  const request = {
    id: 7,
    generation: 2,
    op: 'evaluate',
    args: { script: 'private script' },
    timeout: 1,
  };
  const signal = new AbortController().signal;
  const f = await fixture({
    current: recovery,
    async handle(input, cancellation, onFailure) {
      assert.equal(input, request);
      assert.equal(cancellation, signal);
      onFailure(facts);
      throw original;
    },
  });
  try {
    await f.refresh();
    assert.deepEqual(f.controller.state.recovery.current, recovery);
    f.controller.state.run = {
      phase: 'working',
      message: 'Preserve the primary failure',
      startedAt: '2026-11-03T00:00:00.000Z',
      updatedAt: '2026-11-03T00:00:01.000Z',
      progress: preservedProgress,
    };
    const before = structuredClone({
      run: f.controller.state.run,
      recovery: f.controller.state.recovery,
    });
    const retainedPath = join(f.storage.operations, 'last-browser-failure.json');
    for (const load of [false, true]) {
      if (load)
        Object.assign(facts, { reason: 'load_rejected', op: 'navigate', nativeError: -105 });
      await assert.rejects(
        f.controller.engine.options.browser(request, signal),
        (error) => error === original,
      );
      const event = f.controller.state.activity.at(-1);
      assert.equal(event.stage, 'browser');
      assert.equal(event.level, 'warning');
      assert.match(
        event.message,
        new RegExp(
          `host_${facts.op}; reason=${facts.reason}; request=7; generation=2; invocation=3; document=4;`,
        ),
      );
      assert.match(
        event.message,
        /document_changed=false; contents_destroyed=false; frame_destroyed=false; frame_detached=false; loading=true;/,
      );
      assert.ok(event.message.endsWith(`native_error=${load ? '-105' : 'unknown'}.`));
      assert.ok(event.message.length < 512);
      assert.doesNotMatch(event.message, /private|exception|script|stack|url/i);
      assert.deepEqual(
        { run: f.controller.state.run, recovery: f.controller.state.recovery },
        before,
      );
      await assert.rejects(readFile(retainedPath), { code: 'ENOENT' });
    }
    Object.assign(facts, {
      reason: 'navigation_incomplete',
      op: 'navigate',
      nativeError: null,
      navigationStarted: true,
      conflictingStart: false,
      commitObserved: false,
      commitAdmitted: false,
      loadSettled: false,
      urlEmpty: true,
      requestedRouteMatch: false,
      frameLive: true,
      frameUrlEmpty: true,
      frameRequestedRouteMatch: false,
      httpStatus: null,
    });
    const unknownStages = {
      requestObserved: null,
      responseObserved: null,
      extraInfoObserved: null,
      frameCommitObserved: null,
      loadingFailedObserved: null,
    };
    const networkKeys = [
      'enableReady',
      'enableReadyAtWatch',
      'ambiguous',
      'requestObserved',
      'responseObserved',
      'extraInfoObserved',
      'frameCommitObserved',
      'loadingFailedObserved',
    ];
    const samples = [
      {
        kind: 'profile',
        network: {
          enableReady: true,
          enableReadyAtWatch: true,
          ambiguous: false,
          requestObserved: true,
          responseObserved: false,
          extraInfoObserved: false,
          frameCommitObserved: false,
          loadingFailedObserved: false,
          privateExtra: 'PRIVATE_HEADER https://private.invalid/',
        },
      },
      {
        kind: 'post',
        network: {
          enableReady: true,
          enableReadyAtWatch: false,
          ambiguous: false,
          ...unknownStages,
        },
      },
      { kind: 'other', network: null },
      {
        kind: 'profile',
        network: {
          enableReady: true,
          enableReadyAtWatch: true,
          ambiguous: true,
          ...unknownStages,
          loadingFailedObserved: true,
        },
      },
    ];
    facts.privateExtra = 'PRIVATE_TOP_LEVEL https://private.invalid/' + 'x'.repeat(8192);
    facts.url = 'https://private.invalid/PRIVATE_POST';
    facts.profile = 'PRIVATE_PROFILE';
    facts.shortcode = 'PRIVATE_POST';
    writePrivate(retainedPath, { privateStale: 'PRIVATE_STALE'.repeat(200) }, 4096);
    for (const sample of samples) {
      Object.assign(facts, { requestedRouteKind: sample.kind, network: sample.network });
      const captureStarted = Date.now();
      await assert.rejects(
        f.controller.engine.options.browser(request, signal),
        (error) => error === original,
      );
      const event = f.controller.state.activity.at(-1);
      assert.equal(event.stage, 'browser');
      assert.equal(event.level, 'warning');
      assert.match(event.message, new RegExp(`requested_route_kind=${sample.kind};`));
      if (sample.network === null)
        assert.match(
          event.message,
          /observer_enable_ready=unknown; observer_ready_at_watch=unknown; observer_ambiguous=unknown;/,
        );
      else {
        assert.match(
          event.message,
          new RegExp(
            `observer_enable_ready=true; observer_ready_at_watch=${sample.network.enableReadyAtWatch}; observer_ambiguous=${sample.network.ambiguous};`,
          ),
        );
        if (sample.network.requestObserved === null)
          assert.match(
            event.message,
            /observed_document_request=unknown; observed_document_response=unknown; observed_extra_info=unknown; observed_frame_commit=unknown;/,
          );
        else
          assert.match(
            event.message,
            /observed_document_request=true; observed_document_response=false; observed_extra_info=false; observed_frame_commit=false;/,
          );
      }
      assert.match(
        event.message,
        new RegExp(
          `observed_loading_failure=${sample.network?.loadingFailedObserved ?? 'unknown'};`,
        ),
      );
      assert.ok(event.message.length < 1475);
      assert.doesNotMatch(event.message, /PRIVATE|private\.invalid|exception|script|stack|header/i);
      assert.deepEqual(
        { run: f.controller.state.run, recovery: f.controller.state.recovery },
        before,
      );
      const retainedBytes = await readFile(retainedPath);
      assert.ok(retainedBytes.length <= 4096);
      assert.doesNotMatch(
        retainedBytes.toString(),
        /PRIVATE|private\.invalid|exception|script|stack|header/i,
      );
      const retained = JSON.parse(retainedBytes);
      assert.equal(new Date(retained.capturedAt).toISOString(), retained.capturedAt);
      assert.ok(Date.parse(retained.capturedAt) >= captureStarted);
      assert.ok(Date.parse(retained.capturedAt) <= Date.now());
      assert.deepEqual(retained, {
        format: 1,
        capturedAt: retained.capturedAt,
        reason: 'navigation_incomplete',
        op: 'navigate',
        requestId: 7,
        generation: 2,
        invocation: 3,
        document: 4,
        documentChanged: false,
        contentsDestroyed: false,
        frameDestroyed: false,
        frameDetached: false,
        loading: true,
        nativeError: null,
        navigationStarted: true,
        conflictingStart: false,
        commitObserved: false,
        commitAdmitted: false,
        loadSettled: false,
        urlEmpty: true,
        requestedRouteMatch: false,
        frameLive: true,
        frameUrlEmpty: true,
        frameRequestedRouteMatch: false,
        httpStatus: null,
        requestedRouteKind: sample.kind,
        network:
          sample.network === null
            ? null
            : Object.fromEntries(networkKeys.map((key) => [key, sample.network[key]])),
      });
      const metadata = await lstat(retainedPath);
      assert.equal(metadata.isFile(), true);
      assert.equal(metadata.isSymbolicLink(), false);
      assert.equal(metadata.nlink, 1);
      assertPrivate(metadata);
      assert.equal(
        (await readdir(f.storage.operations)).some((name) => name.startsWith('.atomic-')),
        false,
      );
    }
    Object.assign(facts, {
      httpStatus: 429,
      nativeError: -105,
      document: 0,
      invocation: Number.MAX_SAFE_INTEGER,
      frameDestroyed: null,
      frameDetached: null,
      loading: null,
    });
    await assert.rejects(
      f.controller.engine.options.browser(request, signal),
      (error) => error === original,
    );
    const recognized = readPrivate(retainedPath, 4096);
    assert.equal(recognized.httpStatus, 429);
    assert.equal(recognized.nativeError, -105);
    assert.equal(recognized.document, 0);
    assert.equal(recognized.invocation, Number.MAX_SAFE_INTEGER);
    assert.equal(recognized.loading, null);
    const flagKeys = [
      'documentChanged',
      'contentsDestroyed',
      'frameDestroyed',
      'frameDetached',
      'loading',
      'navigationStarted',
      'conflictingStart',
      'commitObserved',
      'commitAdmitted',
      'loadSettled',
      'urlEmpty',
      'requestedRouteMatch',
      'frameLive',
      'frameUrlEmpty',
      'frameRequestedRouteMatch',
    ];
    for (const key of flagKeys) facts[key] = 'false';
    Object.assign(facts, {
      requestId: -1,
      generation: Infinity,
      invocation: 1.5,
      document: undefined,
      httpStatus: 600,
      nativeError: 2_147_483_648,
      requestedRouteKind: 'unrecognized',
      network: Object.fromEntries(networkKeys.map((key) => [key, 'false'])),
    });
    await assert.rejects(
      f.controller.engine.options.browser(request, signal),
      (error) => error === original,
    );
    const unknown = readPrivate(retainedPath, 4096);
    for (const key of [
      ...flagKeys,
      'requestId',
      'generation',
      'invocation',
      'document',
      'httpStatus',
      'nativeError',
      'requestedRouteKind',
    ])
      assert.equal(unknown[key], null, key);
    assert.deepEqual(unknown.network, Object.fromEntries(networkKeys.map((key) => [key, null])));
    const retained = await readFile(retainedPath);
    for (const reason of ['load_rejected', 'execution_rejected', 'load_pending_at_stop']) {
      Object.assign(facts, { reason, pending: true });
      await assert.rejects(
        f.controller.engine.options.browser(request, signal),
        (error) => error === original,
      );
      assert.deepEqual(
        await readFile(retainedPath),
        retained,
        'later generic failures cannot replace pre-fuse evidence',
      );
    }
    await rm(retainedPath);
    await mkdir(retainedPath, { mode: 0o700 });
    facts.reason = 'navigation_incomplete';
    const beforeWriteFailure = f.controller.state.activity.length;
    await assert.rejects(
      f.controller.engine.options.browser(request, signal),
      (error) => error === original,
    );
    const warnings = f.controller.state.activity.slice(beforeWriteFailure);
    assert.equal(warnings.length, 2);
    assert.equal(warnings[0].message, 'Browser failure evidence could not be preserved.');
    assert.equal(warnings[0].stage, 'browser');
    assert.equal(warnings[0].level, 'warning');
    assert.match(
      warnings[1].message,
      /^Browser failure: host_navigate; reason=navigation_incomplete;/,
    );
    assert.equal((await lstat(retainedPath)).isDirectory(), true);
    assert.equal(
      (await readdir(f.storage.operations)).some((name) => name.startsWith('.atomic-')),
      false,
    );
    assert.deepEqual(
      { run: f.controller.state.run, recovery: f.controller.state.recovery },
      before,
    );
    assert.equal(f.calls.begins, 0);
    assert.deepEqual(f.calls.navigations, []);
    await delay(60);
    assert.equal(f.snapshots.at(-1).activity.at(-1).stage, 'browser');
    assert.deepEqual(f.snapshots.at(-1).run, before.run);
  } finally {
    await f.close();
  }
});

test('run detail distinguishes no-progress phases and claim wait without replacing real counts', () => {
  const run = {
    phase: 'idle',
    message: 'Primary outcome stays unchanged',
    startedAt: '2026-11-03T00:00:00.000Z',
    updatedAt: '2026-11-03T00:00:01.000Z',
    progress: null,
  };
  for (const [phase, expected] of [
    ['idle', 'Ready'],
    ['starting', 'Preparing campaign'],
    ['working', 'Working'],
    ['stopping', 'Settling owned work'],
    ['paused', 'Paused'],
    ['completed', 'Completed'],
    ['needs_attention', 'Needs attention'],
    ['failed', 'Failed'],
  ]) {
    for (const claimWait of [undefined, 'browser_busy']) {
      const input = { ...run, phase, message: claimWaitMessage, claimWait };
      const before = structuredClone(input);
      const waiting = ['starting', 'working'].includes(phase) && claimWait !== undefined;
      assert.equal(runDetail(input), waiting ? 'Waiting for profile access' : expected);
      assert.deepEqual(input, before);
    }
  }
  assert.equal(
    runDetail({ ...run, phase: 'starting', message: `${claimWaitMessage} Additional text.` }),
    'Preparing campaign',
  );
  for (const [progress, expected] of [
    [
      { ...preservedProgress, history_terminal: 2, posts_processed: 1, scope_total: 5 },
      '3/5 posts',
    ],
    [
      { ...preservedProgress, history_terminal: 0, posts_processed: 0, scope_total: 0 },
      '0/0 posts',
    ],
    [{ ...preservedProgress, scope_total: null, discovered: 7 }, '7 discovered'],
    [{ ...preservedProgress, scope_total: null, discovered: 0 }, '0 discovered'],
    [
      { ...preservedProgress, scope_total: 8, coverage_closed: false, unresolved_count: 2 },
      '1 processed · 8 registered · 2 unresolved',
    ],
  ]) {
    const input = { ...run, phase: 'working', message: claimWaitMessage, progress };
    const before = structuredClone(input);
    assert.equal(runDetail(input), expected);
    assert.deepEqual(input, before);
  }
});

test('native claim wait reports server access in the workspace and Activity', async () => {
  const f = await fixture();
  const nativeWait = 'Archive still unavailable.';
  try {
    f.controller.state.run.phase = 'starting';
    f.controller.engine.options.claimWait('claim_archive_unavailable');
    const message = f.controller.state.run.message;
    assert.match(message, /photo archive is unavailable/);
    assert.equal(f.controller.state.activity.at(-1).message, message);
    assert.equal(runDetail(f.controller.state.run), 'Waiting for profile access');
    f.controller.engine.options.event('info', nativeWait);
    assert.equal(f.controller.state.run.message, message);
    f.controller.engine.options.claimWait(null);
    f.controller.engine.options.progress(preservedProgress);
    assert.equal(f.controller.state.run.phase, 'working');
    assert.equal(f.controller.state.run.message, 'Server job claimed. Preparing the browser.');

    const distinctNotice = `${nativeWait} Readiness is unknown.`;
    f.controller.engine.options.event('warning', distinctNotice);
    assert.equal(f.controller.state.activity.at(-1).message, distinctNotice);
  } finally {
    await f.close();
  }
});

test('the photo library opens at the server of this computer and leaves the current owner alone', async () => {
  const f = await fixture({ selectedProfile: 'zeta_profile', current: recovery });
  const opened = [],
    openExternal = electron.openExternal,
    owner = deferred();
  electron.openExternal = async (url) => opened.push(url);
  try {
    for (const extra of [{ url: 'https://example.invalid' }, { token: 'private' }])
      assert.throws(() => parseCommand({ type: 'open-photo-library', ...extra }));
    await f.refresh();
    const invocations = await f.invocations();
    const state = f.controller.state;
    state.run.phase = 'starting';
    state.run.message = claimWaitMessage;
    state.run.claimWait = 'browser_busy';
    f.controller.task = owner.promise;
    const preserved = structuredClone({ run: state.run, recovery: state.recovery });
    // Without a connection there is no address to open.
    assert.equal((await f.controller.execute({ type: 'open-photo-library' })).ok, false);
    for (const address of ['file:///etc', 'https://user:secret@server.example', 'server.example']) {
      await writeFile(f.storage.bootstrapDefault, `api_url = "${address}"\n`);
      assert.equal((await f.controller.execute({ type: 'open-photo-library' })).ok, false);
    }
    assert.deepEqual(opened, []);
    await writeFile(f.storage.bootstrapDefault, 'device = "fixture"\napi_url = "https://server.example/api"\n');
    assert.equal((await f.controller.execute({ type: 'open-photo-library' })).ok, true);
    assert.deepEqual(opened, ['https://server.example/photos']);
    assert.deepEqual({ run: state.run, recovery: state.recovery }, preserved);
    assert.equal(f.controller.busy, true);
    assert.deepEqual(await f.invocations(), invocations);
    assert.equal(f.calls.begins, 0);
    assert.deepEqual(f.calls.navigations, []);
  } finally {
    owner.resolve();
    f.controller.task = null;
    electron.openExternal = openExternal;
    await f.close();
  }
});

test('busy refusals distinguish claim wait, campaign and browser work while preserving recovery and quarantine', async () => {
  const entered = deferred(),
    loaded = deferred();
  const f = await fixture({
    current: recovery,
    presentation: true,
    load: () => {
      entered.resolve();
      return loaded.promise;
    },
  });
  const guidance =
    'Restart MuseLens to restore the browser; your campaign and photos are preserved';
  const commands = [
    { type: 'navigate', address: 'alpha_profile' },
    { type: 'resume' },
    { type: 'refresh-profiles' },
    { type: 'save-current' },
    { type: 'restore', campaignId: recovery.campaign_id },
  ];
  try {
    f.controller.state.run = {
      phase: 'needs_attention',
      message: 'Original carousel navigation failure',
      startedAt: '2026-11-03T00:00:00.000Z',
      updatedAt: '2026-11-03T00:00:01.000Z',
      progress: preservedProgress,
    };
    const before = structuredClone({
      run: f.controller.state.run,
      recovery: f.controller.state.recovery,
    });
    f.controller.browser.quarantined = true;
    assert.equal(f.controller.busy, false);
    for (const command of commands)
      assert.deepEqual(await f.controller.execute(command), { ok: false, message: guidance });

    f.controller.browser.quarantined = false;
    for (const [phase, message, progress, expected] of [
      [
        'starting',
        claimWaitMessage,
        null,
        'To continue an existing job, choose Stop run, then Save for later and restore the matching job in Saved runs. Open Manage queue to review server jobs.',
      ],
      [
        'working',
        'Discovering the selected profile',
        preservedProgress,
        'A campaign is running. Stop and preserve it before another action.',
      ],
      [
        'starting',
        `${claimWaitMessage} Additional text.`,
        null,
        'A campaign is running. Stop and preserve it before another action.',
      ],
      [
        'stopping',
        claimWaitMessage,
        preservedProgress,
        'Wait for the current run to stop; recovery is preserved',
      ],
      ['paused', claimWaitMessage, preservedProgress, 'Wait for the current operation to settle'],
    ]) {
      const owner = deferred();
      f.controller.state.run = {
        ...before.run,
        phase,
        message,
        progress,
        claimWait: message === claimWaitMessage ? 'browser_busy' : undefined,
      };
      f.controller.task = owner.promise;
      const owned = structuredClone({
        run: f.controller.state.run,
        recovery: f.controller.state.recovery,
      });
      try {
        assert.equal(f.controller.busy, true);
        for (const command of commands)
          assert.deepEqual(await f.controller.execute(command), { ok: false, message: expected });
        assert.deepEqual(
          { run: f.controller.state.run, recovery: f.controller.state.recovery },
          owned,
        );
        assert.equal(f.calls.begins, 0);
        assert.deepEqual(f.calls.navigations, []);
        assert.deepEqual(await f.invocations(), []);
      } finally {
        owner.resolve();
        await owner.promise;
        f.controller.task = null;
      }
    }
    f.controller.state.run = structuredClone(before.run);
    assert.equal((await f.controller.execute({ type: 'navigate', address: 'alpha_profile' })).ok, true);
    await entered.promise;
    f.controller.browser.quarantined = true;
    assert.equal(f.controller.busy, true);
    for (const command of commands)
      assert.deepEqual(await f.controller.execute(command), {
        ok: false,
        message: 'Wait for the current browser operation to settle',
      });
    loaded.resolve();
    await settled(f.controller);
    assert.equal(f.controller.busy, false);
    assert.equal(f.controller.browser.quarantined, true);
    assert.deepEqual(await f.controller.execute(commands[0]), { ok: false, message: guidance });
    assert.deepEqual(
      { run: f.controller.state.run, recovery: f.controller.state.recovery },
      before,
    );
    assert.equal(f.calls.begins, 0);
    assert.equal(f.calls.navigations.length, 1);
    assert.deepEqual(await f.invocations(), []);
  } finally {
    loaded.resolve();
    await f.close();
  }
});


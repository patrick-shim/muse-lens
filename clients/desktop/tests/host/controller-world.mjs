// A real controller with an invented window, engine and browser, for the tests beside.
import assert from 'node:assert/strict';
import { after, before } from 'node:test';
import { chmod, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { EventEmitter } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { build } from 'esbuild';
import { files, startsScripts, system } from './system.mjs';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-controller-test-${randomUUID()}`;
let harness;
let Controller,
  check,
  emptyState,
  Storage,
  claimWaitMessage,
  ClientFault;
export const writePrivate = files.write, readPrivate = files.read;
export const parseCommand = (value) => check(value, system.captionCommand);
export const electron = {
  openExternal: async () => {},
};
export const profiles = [
  { id: 1, username: 'zeta_profile' },
  { id: 2, username: 'alpha_profile' },
];
export const recovery = {
  profile_username: 'alpha_profile',
  campaign_id: '11111111-1111-4111-8111-111111111111',
  job_id: '22222222-2222-4222-8222-222222222222',
  disposition: 'resumable',
};
export const preservedProgress = {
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
export const catalog = (current = null, saved = []) => ({
  profiles,
  recovery: current,
  saved_runs: saved,
  can_save_current: current !== null,
  cooldown_readiness:
    current?.disposition === 'resumable' && current.job_id && current.profile_username
      ? 'ready'
      : 'blocked',
});
export function deferred() {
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
        "export { Controller } from './src/host/controller/controller.ts'; export { command as check } from './src/host/controller/command.ts'; export { emptyState } from './src/host/base/contracts.ts'; export { Storage } from './src/host/base/storage.ts'; export { claimWaitMessage } from './src/host/base/run-presentation.ts'; export { ClientFault } from './src/host/base/protocol.ts';",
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
    claimWaitMessage,
    ClientFault,
  } = await import(pathToFileURL(outfile).href));
});

after(async () => {
  delete globalThis[Symbol.for(stubKey)];
  if (harness) {
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(readFile(join(harness, 'controller.bundle.mjs')), { code: 'ENOENT' });
  }
});

export async function settled(controller) {
  const deadline = performance.now() + 20_000;
  while (controller.busy) {
    if (performance.now() > deadline) assert.fail('The owned controller operation did not settle');
    await delay(10);
  }
}

export async function fixture({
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
  pageLost = false,
  everybody = false,
  live = {},
} = {}) {
  const root = await realpath(await mkdtemp(join(harness, 'fixture-')));
  await chmod(root, 0o700);
  const storage = new Storage(root, files);
  await mkdir(dirname(storage.bootstrapDefault), { recursive: true, mode: 0o700 });
  storage.save({
    settings: {
      extensiveTracing: false,
    },
    selectedProfile,
    everybody,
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
    const { fixtureFailure, fixtureGate, fixtureDies, ...catalog }=JSON.parse(readFileSync(catalogFile,'utf8'));
    if(fixtureDies)process.exit(1);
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
    if(runResults[index]?.fixtureDies)process.exit(1);
    if(runResults[index]?.fixtureEnds){finish({v:1,type:'result',ok:false,message:'Fixture ended.',summary:{},situation:runResults[index].fixtureEnds});return;}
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
  }else if(mode==='enroll'&&existsSync(new URL('./away',import.meta.url))){
    finish({v:1,type:'result',ok:false,message:'Nobody answers.',summary:{},situation:'server_lost'});
  }else if(mode==='enroll'){
    // It waits for the owner of the server until it is ended, on Windows by a word.
    input.once('line',()=>process.exit(1));
    send({v:1,type:'connecting',digits:'042917'});
    held('accepted',()=>finish({v:1,type:'result',ok:true,message:'Connected.',summary:{}}));
  }else finish({v:1,type:'result',ok:false,message:'Unexpected fixture engine mode.',summary:{}});
});
`;
  const engine = join(root, 'engine.mjs');
  await writeFile(engine, script, { mode: 0o700 });
  const processor = join(root, 'processor.mjs');
  await writeFile(processor, `#!${process.execPath}\nprocess.exit(1);\n`, { mode: 0o700 });
  await writeFile(
    join(root, 'trace-contract.json'),
    await readFile(join(sourceRoot, '../shared/Resources/trace-contract.json')),
    { mode: 0o600 },
  );
  if (tracingUnavailable)
    await writeFile(join(storage.operations, 'tracing'), 'Owned fixture blocks trace storage.\n', {
      mode: 0o600,
    });
  const calls = { begins: 0, ends: 0, navigations: [] };
  let browserFocused = false;
  const page = () => {
    let destroyed = false;
    return Object.assign(new EventEmitter(), {
      isDestroyed: () => destroyed,
      isFocused: () => browserFocused,
      destroy() {
        destroyed = true;
        this.emit('destroyed');
      },
    });
  };
  const browser = {
    contents: page(),
    /** Another page takes the place of this one, as the real browser does it. */
    renew() {
      this.contents.destroy();
      this.contents = page();
    },
    quarantined: false,
    rateLimitResponse: () => rateLimitResponse,
    pageLost,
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
    leave() {},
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
    live,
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

export { emptyState, claimWaitMessage, ClientFault };

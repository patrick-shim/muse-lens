import assert from 'node:assert/strict';
import { chmod, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { engineOfScripts, programs } from './system.mjs';

const { EngineHost } = await engineOfScripts();
const { AwakeLimit } = await import('../../out/test/host/base/awake-limit.mjs');
// Windows ends a program at once with every signal, so only the word can be tested there.
const signals = { skip: process.platform === 'win32' };
const result = { v: 1, type: 'result', ok: true, message: 'Finished.', summary: {} };
const profileFrame = {
  v: 1,
  type: 'profiles',
  profiles: [{ id: 1, username: 'fixture_profile' }],
  recovery: null,
  saved_runs: [],
  can_save_current: false,
  cooldown_readiness: 'blocked',
};
const progressFrame = {
  v: 1,
  type: 'progress',
  snapshot: {
    profile: 'fixture_profile',
    phase: 'analysis',
    profile_total: 2,
    discovered: 2,
    scope_total: 2,
    coverage_closed: true,
    unresolved_count: 0,
    history_terminal: 0,
    posts_processed: 0,
    posts_deferred: 0,
    human: 1,
    uncertain: 0,
    non_human: 0,
    analysis_disabled: 0,
    analysis_errors: 0,
    saved: 0,
    filtered: 0,
    pending: 0,
    failed: 0,
  },
};
const prelude = `import { createInterface } from 'node:readline';
const send = value => process.stdout.write(JSON.stringify(value)+'\\n');
const finish = (value, code=0) => process.stdout.write(JSON.stringify(value)+'\\n',()=>process.exit(code));
const input = createInterface({input:process.stdin});
`;

async function fixture(
  body,
  processor = `input.on('line',line=>{const r=JSON.parse(line);send({v:1,type:'response',id:r.id,generation:0,ok:true,result:'{}'});});input.on('close',()=>process.exit(0));`,
  observer = {},
) {
  const root = await realpath(await mkdtemp(join(tmpdir(), 'muselens-engine-test-')));
  await chmod(root, 0o700);
  const executable = async (name, source) => {
    const target = join(root, name);
    await writeFile(target, `#!${process.execPath}\n${prelude}${source}`, { mode: 0o700 });
    return target;
  };
  const enginePath = await executable('engine.mjs', body);
  const processorPath = await executable('processor.mjs', processor);
  const events = [],
    progress = [],
    processing = [],
    catalogs = [];
  const host = new EngineHost({
    enginePath,
    processorPath,
    resources: root,
    cwd: root,
    programs: programs(observer.endings),
    browser:
      observer.browser ??
      (async (request) =>
        request.op === 'begin' ? 'ready' : request.op === 'close' ? 'closed' : 'fixture'),
    event: (level, message, ...told) => {
      events.push({ level, message });
      observer.event?.(level, message, ...told);
    },
    claimWait: (reason) => observer.claimWait?.(reason),
    pause: (news) => observer.pause?.(news),
    ...(observer.silence ? { silence: observer.silence } : {}),
    ...(observer.paceFacts ? { paceFacts: observer.paceFacts } : {}),
    progress: (value) => {
      progress.push(value);
    },
    processing: (value) => processing.push(value),
    catalog: (value) => {
      catalogs.push(value);
    },
  });
  return {
    host,
    root,
    bootstrap: join(root, 'bootstrap.toml'),
    events,
    progress,
    processing,
    catalogs,
    async close() {
      await host.stop();
      await rm(root, { recursive: true, force: false });
      await assert.rejects(readFile(join(root, 'engine.mjs')), { code: 'ENOENT' });
    },
  };
}

test(
  'engine qualifies catalog only after final result, EOF and exit',
  { timeout: 20_000 },
  async () => {
    const f = await fixture(
      `input.once('line',()=>{send(${JSON.stringify(profileFrame)});send(${JSON.stringify({ ...result, summary: { profiles: 1 } })});setTimeout(()=>process.exit(0),80);});`,
    );
    try {
      const work = f.host.run('profiles', f.bootstrap);
      assert.equal(f.host.busy, true);
      await assert.rejects(f.host.run('check', f.bootstrap), (error) => error.code === 'busy');
      await delay(25);
      assert.equal(f.catalogs.length, 0);
      const outcome = await work;
      assert.equal(outcome.result.ok, true);
      assert.equal(outcome.transportValid, true);
      assert.equal(outcome.exitCode, 0);
      assert.deepEqual(outcome.catalog?.profiles, profileFrame.profiles);
      assert.equal(f.catalogs.length, 1);
      assert.equal(f.host.busy, false);
    } finally {
      await f.close();
    }
  },
);

test('an engine that hangs is ended, and one that waits is not', { timeout: 20_000 }, async () => {
  const run = async (engine, observer = {}) => {
    const f = await fixture(`input.once('line',()=>{${engine}});`, undefined, { silence: 600, ...observer });
    try {
      return { ...(await f.host.run('run', f.bootstrap)), events: f.events };
    } finally {
      await f.close();
    }
  };
  const hung = await run(`send({v:1,type:'event',level:'info',message:'Begun.'});setInterval(()=>{},1000);`);
  assert.equal(hung.result.situation, 'engine_ended');
  assert.equal(hung.stopped, false);
  assert.equal(hung.transportValid, true);
  assert.match(hung.events.at(-1).message, /said nothing for minutes/);

  const signs = await run(`setInterval(()=>send({v:1,type:'alive'}),100);setTimeout(()=>finish(${JSON.stringify(result)}),1500);`);
  assert.equal(signs.result.ok, true);

  // What the engine asked for takes this long, and it has nothing to say meanwhile.
  const waits = await run(
    `send({v:1,type:'request',id:1,generation:0,op:'pace_facts',args:{},timeout:30});input.once('line',()=>finish(${JSON.stringify(result)}));`,
    { paceFacts: () => delay(1500, '{}') },
  );
  assert.equal(waits.result.ok, true);
});

test('a rest says whether it is from the list', { timeout: 20_000 }, async () => {
  const told = async (more) => {
    const pauses = [];
    const pause = { v: 1, type: 'pause', reason: 'limit', seconds: 1210, ...more };
    const f = await fixture(`input.once('line',()=>{send(${JSON.stringify(pause)});finish(${JSON.stringify(result)});});`, undefined, { pause: (news) => pauses.push(news) });
    try {
      return { pauses, valid: (await f.host.run('run', f.bootstrap)).transportValid };
    } finally {
      await f.close();
    }
  };
  const rest = { reason: 'limit', seconds: 1210 };
  assert.deepEqual(await told({}), { pauses: [rest], valid: true });
  assert.deepEqual(await told({ list: true }), { pauses: [{ ...rest, list: true }], valid: true });
  assert.deepEqual(await told({ list: 'posts' }), { pauses: [], valid: false });
});

test(
  'engine rejects duplicate keys, post-result frames, trailing bytes and bad exit',
  { timeout: 20_000 },
  async () => {
    const frames = [
      { text: JSON.stringify(result).replace('"v":1', '"v":1,"v":1'), valid: false, code: 0 },
      {
        text: `${JSON.stringify(result)}\n${JSON.stringify({ v: 1, type: 'event', level: 'info', message: 'Late.' })}`,
        valid: false,
        code: 0,
      },
      { text: `${JSON.stringify(result)}\npartial`, valid: false, code: 0, raw: true },
      { text: `${JSON.stringify(result)}\n${JSON.stringify(result)}`, valid: false, code: 0 },
      { text: JSON.stringify(result), valid: true, code: 2 },
    ];
    for (const frame of frames) {
      const f = await fixture(
        `input.once('line',()=>process.stdout.write(${JSON.stringify(frame.text + (frame.raw ? '' : '\n'))},()=>process.exit(${frame.code})));`,
      );
      try {
        const outcome = await f.host.run('check', f.bootstrap);
        assert.equal(outcome.result.ok, false);
        assert.equal(outcome.transportValid, frame.valid);
        assert.equal(outcome.catalog, null);
      } finally {
        await f.close();
      }
    }
  },
);

test('engine does not publish catalog from failed qualification', { timeout: 20_000 }, async () => {
  for (const extra of [
    { ...result, summary: { profiles: 2 } },
    { ...result, summary: { profiles: 1 } },
  ]) {
    const badExit = extra.summary.profiles === 1 ? 3 : 0;
    const f = await fixture(
      `input.once('line',()=>{send(${JSON.stringify(profileFrame)});finish(${JSON.stringify(extra)},${badExit});});`,
    );
    try {
      const outcome = await f.host.run('profiles', f.bootstrap);
      assert.equal(outcome.result.ok, false);
      assert.equal(outcome.catalog, null);
      assert.equal(f.catalogs.length, 0);
    } finally {
      await f.close();
    }
  }
});

test(
  'only a profiles invocation catalog can use the four MiB frame limit',
  { timeout: 10000 },
  async () => {
    for (const [mode, isCatalog, bytes, admitted] of [
      ['profiles', true, 4_194_303, true],
      ['profiles', true, 4_194_304, false],
      ['profiles', false, 1_048_576, false],
      ['check', true, 1_048_576, false],
    ]) {
      const f = await fixture(`
      input.once('line', () => {
        const frame = ${JSON.stringify(isCatalog ? profileFrame : { v: 1, type: 'event', level: 'info', message: 'Large event.' })};
        if (${isCatalog}) {
          frame.profiles = Array.from({length: 3000}, (_, index) => ({
            id: index + 1, username: 'fixture_' + index, folder: '가'.repeat(85),
          }));
        }
        const body = JSON.stringify(frame);
        const padded = body + ' '.repeat(${bytes} - Buffer.byteLength(body));
        process.stdout.write(padded + '\\n', () => finish({
          ...${JSON.stringify(result)}, summary: {profiles: frame.profiles?.length ?? 0},
        }));
      });
    `);
      try {
        const outcome = await f.host.run(mode, f.bootstrap);
        assert.equal(outcome.transportValid, admitted);
        assert.equal(outcome.result.ok, admitted);
        assert.equal(f.catalogs.length, admitted ? 1 : 0);
        assert.equal(
          f.events.some(({ message }) => message === 'Large event.'),
          false,
        );
        if (admitted) {
          assert.equal(outcome.catalog?.profiles.length, 3000);
          assert.equal(outcome.catalog?.profiles[2999]?.folder, '가'.repeat(85));
        }
      } finally {
        await f.close();
      }
    }
  },
);

test('engine admits only closed, coherent cooldown readiness projections', async () => {
  const current = {
    profile_username: 'fixture_profile',
    campaign_id: '11111111-1111-4111-8111-111111111111',
    job_id: '22222222-2222-4222-8222-222222222222',
    disposition: 'resumable',
  };
  const ready = { ...profileFrame, recovery: current, cooldown_readiness: 'ready' };
  const temporary = {
    ...profileFrame,
    profiles: [],
    recovery: { ...current, disposition: 'needs_attention' },
    cooldown_readiness: 'temporarily_unverified',
  };
  for (const [frame, ok, admitted] of [
    [ready, true, true],
    [{ ...ready, cooldown_readiness: 'pending_processing' }, true, true],
    [temporary, false, true],
    [ready, false, false],
    [{ ...ready, cooldown_readiness: undefined }, true, false],
    [{ ...ready, cooldown_readiness: 'unknown' }, true, false],
    [{ ...ready, recovery: { ...current, job_id: null } }, true, false],
    [{ ...ready, recovery: { ...current, profile_username: null } }, true, true],
    [{ ...ready, cooldown_readiness: 'temporarily_unverified' }, true, false],
    [{ ...temporary, can_save_current: true }, false, false],
  ]) {
    const final = { ...result, ok, summary: ok ? { profiles: frame.profiles.length } : {} };
    const f = await fixture(
      `input.once('line',()=>{send(${JSON.stringify(frame)});finish(${JSON.stringify(final)},${ok ? 0 : 1});});`,
    );
    try {
      const outcome = await f.host.run('profiles', f.bootstrap);
      assert.equal(outcome.transportValid, admitted);
      assert.equal(outcome.result.ok, ok && admitted);
      assert.equal(
        outcome.catalog?.cooldown_readiness,
        admitted ? frame.cooldown_readiness : undefined,
      );
      assert.equal(f.catalogs.length, Number(admitted));
    } finally {
      await f.close();
    }
  }
});

test(
  'engine owns request IDs and replies to stale generations without browser mutation',
  { timeout: 20_000 },
  async () => {
    let calls = 0;
    const f = await fixture(
      `let stage=0;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:2,op:'evaluate',args:{script:'String(1)'},timeout:1});}
else if(r.id===2){finish({v:1,type:'result',ok:r.ok===false&&r.code==='stale_session',message:'Stale generation refused.',summary:{}});}});`,
      undefined,
      {
        browser: async () => {
          calls++;
          return 'ready';
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.ok, true);
      assert.equal(calls, 1);
    } finally {
      await f.close();
    }
    const duplicate = await fixture(
      `input.once('line',()=>{send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});send({v:1,type:'request',id:1,generation:1,op:'evaluate',args:{script:'String(1)'},timeout:1});});`,
    );
    try {
      const outcome = await duplicate.host.run('run', duplicate.bootstrap);
      assert.equal(outcome.transportValid, false);
      assert.equal(outcome.result.ok, false);
    } finally {
      await duplicate.close();
    }
  },
);

test(
  'expired browser work settles before the next serial command is dispatched',
  { timeout: 20_000 },
  async () => {
    let settling = false,
      settled = false,
      overlap = false;
    let remaining = null;
    const calls = [];
    const f = await fixture(
      `let stage=0;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:1,op:'evaluate',args:{script:'pending'},timeout:.1});}
else if(r.id===2){if(r.ok||r.code!=='timeout'){finish({v:1,type:'result',ok:false,message:'Expected timeout.',summary:{}});return;}send({v:1,type:'request',id:3,generation:1,op:'evaluate',args:{script:'fresh'},timeout:1});}
else if(r.id===3){finish({v:1,type:'result',ok:r.ok&&r.result==='settled',message:'Expired browser settlement.',summary:{}});}});`,
      undefined,
      {
        browser: async (request, signal) => {
          calls.push(request.id);
          if (request.id === 1) return 'ready';
          if (request.id === 2)
            return new Promise((resolve) => {
              signal.addEventListener(
                'abort',
                () => {
                  settling = true;
                  setTimeout(() => {
                    settled = true;
                    settling = false;
                    resolve('late');
                  }, 120);
                },
                { once: true },
              );
            });
          remaining = request.timeout;
          overlap = settling || !settled;
          return overlap ? 'overlap' : 'settled';
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(overlap, false, 'a timeout reply must not release unfinished browser cleanup');
      assert.deepEqual(calls, [1, 2, 3]);
      assert.equal(outcome.result.ok, true);
      assert(
        remaining > 0 && remaining < 0.95,
        'settlement wait must reduce the dispatched request budget',
      );
      assert(
        f.events.some(
          (event) =>
            event.message ===
            'Browser command refused: op=evaluate; code=timeout; request=2; generation=1.',
        ),
      );
    } finally {
      await f.close();
    }
  },
);

test(
  'ordinary concurrent browser work remains busy without aborting its owner',
  { timeout: 20_000 },
  async () => {
    const calls = [];
    let cancelled = false;
    const f = await fixture(
      `let stage=0,busy=false;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:1,op:'evaluate',args:{script:'owned'},timeout:1});send({v:1,type:'request',id:3,generation:1,op:'evaluate',args:{script:'foreign'},timeout:1});}
else if(r.id===3){busy=!r.ok&&r.code==='busy';}
else if(r.id===2){finish({v:1,type:'result',ok:busy&&r.ok&&r.result==='owned',message:'Concurrent owner refused.',summary:{}});}});`,
      undefined,
      {
        browser: async (request, signal) => {
          calls.push(request.id);
          if (request.id === 1) return 'ready';
          await delay(80);
          cancelled = signal.aborted;
          return 'owned';
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.ok, true);
      assert.deepEqual(calls, [1, 2]);
      assert.equal(cancelled, false);
      assert(
        f.events.some(
          (event) =>
            event.message ===
            'Browser command refused: op=evaluate; code=busy; request=3; generation=1.',
        ),
      );
    } finally {
      await f.close();
    }
  },
);

test(
  'waiting for expired browser cleanup consumes the next request deadline',
  { timeout: 20_000 },
  async () => {
    const calls = [];
    const f = await fixture(
      `let stage=0;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:1,op:'evaluate',args:{script:'pending'},timeout:.1});}
else if(r.id===2){send({v:1,type:'request',id:3,generation:1,op:'evaluate',args:{script:'must_not_run'},timeout:.1});}
else if(r.id===3){finish({v:1,type:'result',ok:!r.ok&&r.code==='timeout',message:'Cleanup deadline.',summary:{}});}});`,
      undefined,
      {
        browser: async (request, signal) => {
          calls.push(request.id);
          if (request.id === 1) return 'ready';
          if (request.id === 2)
            return new Promise((resolve) =>
              signal.addEventListener('abort', () => setTimeout(() => resolve('late'), 220), {
                once: true,
              }),
            );
          return 'unexpected';
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.deepEqual(calls, [1, 2], 'an expired waiting request must never reach the browser');
      assert.equal(outcome.result.ok, true);
    } finally {
      await f.close();
    }
  },
);

test(
  'a cancelled replacement replies in its requested generation without browser mutation',
  { ...signals, timeout: 20_000 },
  async () => {
    const calls = [];
    const f = await fixture(
      `let stage=0;process.on('SIGINT',()=>{send({v:1,type:'request',id:2,generation:2,op:'replace',args:{previous_generation:1},timeout:.2});setTimeout(()=>finish({v:1,type:'result',ok:false,message:'Missing replacement cancellation.',summary:{}}),600);});input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'event',level:'info',message:'Ready for cancellation.'});}
else if(r.id===2){finish({v:1,type:'result',ok:false,message:!r.ok&&r.code==='cancelled'?'Replacement cancellation acknowledged.':'Unexpected replacement reply.',summary:{}});}});`,
      undefined,
      {
        browser: async (request) => {
          calls.push(request.id);
          return 'ready';
        },
        event: (_level, message) => {
          if (message === 'Ready for cancellation.') void f.host.stop();
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.message, 'Replacement cancellation acknowledged.');
      assert.equal(outcome.transportValid, true);
      assert.deepEqual(calls, [1]);
    } finally {
      await f.close();
    }
  },
);

test(
  'processing status admits only validated provider and pinned confidence projections',
  // It starts a helper for every case, one after the other.
  { timeout: 20000 },
  async () => {
    const snapshot = {
      provider: 'onnx_coreml',
      confidence_threshold: 0.4,
      uncertain_threshold: null,
      device: 'auto',
    };
    const both = { ...snapshot, uncertain_threshold: 0.291 };
    const unread = { ...snapshot, confidence_threshold: null, device: null };
    const valid = [snapshot, both, unread];
    const { uncertain_threshold: _, ...missing } = snapshot;
    for (const value of [
      ...valid,
      missing,
      { ...both, uncertain_threshold: 0 },
      { ...both, uncertain_threshold: 0.4 },
      { ...both, uncertain_threshold: '0.291' },
      { ...unread, uncertain_threshold: 0.291 },
      { ...snapshot, provider: ['onnx_coreml'] },
      { ...snapshot, device: 'cpu' },
      { ...snapshot, confidence_threshold: 0 },
      { ...snapshot, extra: true },
    ]) {
      const f = await fixture(
        `input.once('line',()=>{send(${JSON.stringify({ v: 1, type: 'processing', snapshot: value })});finish(${JSON.stringify(result)});});`,
      );
      try {
        const outcome = await f.host.run('enroll', f.bootstrap);
        assert.equal(outcome.transportValid, valid.includes(value));
        assert.deepEqual(f.processing, valid.includes(value) ? [value] : []);
      } finally {
        await f.close();
      }
    }
  },
);

test(
  'processing helper is persistent, serial and returns exact strings',
  { timeout: 20_000 },
  async () => {
    const helper = `let count=0;input.on('line',line=>{const r=JSON.parse(line);send({v:1,type:'response',id:r.id,generation:0,ok:true,result:JSON.stringify({count:++count})});});input.on('close',()=>process.exit(0));`;
    const f = await fixture(
      `let stage=0;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:1});}
else if(r.id===1&&r.result==='{"count":1}'){send({v:1,type:'request',id:2,generation:0,op:'processing_readiness',args:{},timeout:1});}
else{finish({v:1,type:'result',ok:r.id===2&&r.result==='{"count":2}',message:'Serialized helper.',summary:{}});}});`,
      helper,
    );
    try {
      const outcome = await f.host.run('enroll', f.bootstrap);
      assert.equal(outcome.result.ok, true);
      assert.equal(outcome.transportValid, true);
    } finally {
      await f.close();
    }
  },
);

test(
  'processing response identity corruption invalidates transport',
  { timeout: 20_000 },
  async () => {
    const f = await fixture(
      `input.once('line',()=>send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:1}));`,
      `input.on('line',line=>{const r=JSON.parse(line);send({v:1,type:'response',id:r.id+1,generation:0,ok:true,result:'{}'});});`,
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.ok, false);
      assert.equal(outcome.transportValid, false);
    } finally {
      await f.close();
    }
  },
);

test(
  'processing deadline kills its owned helper and never accepts the late response',
  { timeout: 20_000 },
  async () => {
    const f = await fixture(
      `let first=true;input.on('line',line=>{const r=JSON.parse(line);if(first){first=false;send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:.1});}
else{finish({v:1,type:'result',ok:false,message:r.ok===false&&r.code==='timeout'?'Processing deadline preserved.':'Unexpected processing result.',summary:{}},1);}});`,
      `let pending;process.on('SIGTERM',()=>setTimeout(()=>{if(pending)send({v:1,type:'response',id:pending.id,generation:0,ok:true,result:'late'});process.exit(0);},30));input.on('line',line=>{pending=JSON.parse(line);});`,
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.ok, false);
      assert.equal(outcome.result.message, 'Processing deadline preserved.');
      assert.equal(outcome.transportValid, true);
      assert.equal(f.host.busy, false);
    } finally {
      await f.close();
    }
  },
);

// The engine tells of its work and asks the helper in two frames, so a stop can come between them.
for (const [name, asksAfter] of [['', 0], [', also before the helper is asked', 300]]) test(
  `Stop drains owned helper, discards late processing and permits bounded browser close${name}`,
  { ...signals, timeout: 20_000 },
  async () => {
    let pending;
    const processingStarted = new Promise((resolve) => {
      pending = resolve;
    });
    const closedSignals = [];
    const helper = `import {writeFileSync} from 'node:fs';let count=0,last;const tell=(name)=>writeFileSync(new URL(name,import.meta.url),'done');
input.on('close',()=>{if(count===1)tell('./helper-closed');});
process.on('SIGTERM',()=>setTimeout(()=>{if(last)send({v:1,type:'response',id:last.id,generation:0,ok:true,result:'late'});tell('./helper-closed');process.exit(0);},60));
input.on('line',line=>{last=JSON.parse(line);if(++count===1)send({v:1,type:'response',id:last.id,generation:0,ok:true,result:'ready'});else tell('./helper-works');});`;
    const body = `let stage=0;process.on('SIGINT',()=>send({v:1,type:'request',id:4,generation:1,op:'close',args:{},timeout:1}));
input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){if(process.argv[2]==='check'){finish(${JSON.stringify(result)});return;}send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===2){send(${JSON.stringify(progressFrame)});send({v:1,type:'event',level:'info',message:'Processing pending.'});setTimeout(()=>send({v:1,type:'request',id:3,generation:0,op:'processing_readiness',args:{},timeout:2}),${asksAfter});}
else if(r.id===4){finish({v:1,type:'result',ok:false,message:'Stopped with recovery preserved.',summary:{}},130);}});`;
    const f = await fixture(body, helper, {
      event: (_level, message) => {
        if (message === 'Processing pending.') pending();
      },
      browser: async (request, signal) => {
        if (request.op === 'close') closedSignals.push(signal.aborted);
        return request.op === 'begin' ? 'ready' : 'closed';
      },
    });
    try {
      const work = f.host.run('run', f.bootstrap);
      await processingStarted;
      const works = () => readFile(join(f.root, 'helper-works'), 'utf8').then(() => true, () => false);
      while (asksAfter === 0 && !(await works())) await delay(5);
      const stopping = f.host.stop();
      assert.equal(f.host.busy, true);
      await stopping;
      const outcome = await work;
      assert.equal(outcome.stopped, true);
      assert.equal(outcome.result.ok, false);
      assert.equal(outcome.transportValid, true);
      assert.deepEqual(closedSignals, [false]);
      assert.equal(f.progress.at(-1)?.human, 1);
      assert.equal(await readFile(join(f.root, 'helper-closed'), 'utf8'), 'done');
      assert.equal(await works(), asksAfter === 0);
      assert.equal(f.host.busy, false);
      assert.equal((await f.host.run('check', f.bootstrap)).result.ok, true);
    } finally {
      await f.close();
    }
  },
);

test(
  'enrollment secrets stay on stdin and runtime environment is sanitized',
  { timeout: 20_000 },
  async () => {
    const code = 'fixture-enrollment-secret-01234567890123456789';
    const f = await fixture(
      `input.once('line',line=>{const c=JSON.parse(line);finish({v:1,type:'result',ok:c.enrollment_code===${JSON.stringify(code)}&&!process.argv.some(a=>a.includes(${JSON.stringify(code)}))&&process.env.MUSELENS_PRIVATE_FIXTURE===undefined,message:'Enrollment channel verified.',summary:{}});});`,
    );
    process.env['MUSELENS_PRIVATE_FIXTURE'] = 'must-not-inherit';
    try {
      assert.equal(
        (
          await f.host.run('enroll', f.bootstrap, {
            enrollmentCode: code,
            agentName: 'Fixture client',
          })
        ).result.ok,
        true,
      );
    } finally {
      delete process.env['MUSELENS_PRIVATE_FIXTURE'];
      await f.close();
    }
  },
);

test(
  'private frame primitive discriminants cannot be coerced from arrays',
  { timeout: 20_000 },
  async () => {
    const recovery = {
      profile_username: 'fixture_profile',
      campaign_id: '11111111-1111-4111-8111-111111111111',
      job_id: null,
      disposition: ['resumable'],
    };
    const invalid = [
      {
        mode: 'run',
        frame: { v: 1, type: 'request', id: 1, generation: 1, op: ['begin'], args: {}, timeout: 1 },
      },
      {
        mode: 'run',
        frame: { ...progressFrame, snapshot: { ...progressFrame.snapshot, phase: ['analysis'] } },
      },
      { mode: 'profiles', frame: { ...profileFrame, recovery } },
    ];
    for (const value of invalid) {
      let mutations = 0;
      const f = await fixture(
        `input.once('line',()=>{send(${JSON.stringify(value.frame)});setTimeout(()=>finish(${JSON.stringify(result)}),200);});`,
        undefined,
        {
          browser: async () => {
            mutations++;
            return 'ready';
          },
        },
      );
      try {
        const outcome = await f.host.run(value.mode, f.bootstrap);
        assert.equal(outcome.transportValid, false);
        assert.equal(mutations, 0);
        assert.equal(f.progress.length, 0);
        assert.equal(f.catalogs.length, 0);
      } finally {
        await f.close();
      }
    }
    const f = await fixture(
      `input.once('line',()=>send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:1}));`,
      `input.on('line',line=>{const r=JSON.parse(line);send({v:1,type:'response',id:r.id,generation:0,ok:false,code:['timeout']});});`,
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.transportValid, false);
      assert.equal(outcome.result.ok, false);
    } finally {
      await f.close();
    }
  },
);

test('ordinary campaign config preserves photo progress without extra capabilities', async () => {
  const f = await fixture(
    `input.once('line',line=>{const config=JSON.parse(line);if(JSON.stringify(config)!==JSON.stringify({v:1,type:'config'}))throw Error('Unexpected config capability');send(${JSON.stringify(progressFrame)});finish(${JSON.stringify(result)});});`,
  );
  try {
    const outcome = await f.host.run('run', f.bootstrap, {
      campaignId: '11111111-1111-4111-8111-111111111111',
      profile: 'fixture_profile',
    });
    assert.equal(outcome.result.ok, true);
    assert.equal(outcome.transportValid, true);
    assert.deepEqual(f.progress, [progressFrame.snapshot]);
  } finally {
    await f.close();
  }
});

test('a failed photo check leaves its reason and the format of the photo in the log', async () => {
  const ask = {
    v: 1,
    type: 'request',
    id: 1,
    generation: 0,
    op: 'analyze_image',
    args: {
      path: join(tmpdir(), 'photo'),
      declared_mime: 'image/webp',
      expected_sha256: 'a'.repeat(64),
      expected_byte_size: 1,
      policy: {},
    },
    timeout: 5,
  };
  for (const [more, valid, words] of [
    [`,reason:'file_error_32'`, true, 'reason=file_error_32'],
    ['', true, 'reason=none given'],
    [`,reason:'C:/a folder'`, false, null],
  ]) {
    const f = await fixture(
      `let first=true;input.on('line',line=>{if(first){first=false;send(${JSON.stringify(ask)});return;}
finish({v:1,type:'result',ok:false,message:JSON.parse(line).code,summary:{}},1);});`,
      `input.on('line',line=>send({v:1,type:'response',id:JSON.parse(line).id,generation:0,ok:false,code:'processing_failed'${more}}));input.on('close',()=>process.exit(0));`,
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.transportValid, valid, more);
      const told = f.events.filter((event) => event.message.startsWith('Photo check failed'));
      assert.deepEqual(
        told.map((event) => event.message),
        valid ? [`Photo check failed: code=processing_failed; ${words}; format=image/webp.`] : [],
      );
    } finally {
      await f.close();
    }
  }
});

test('only a run and the first check get the pace facts of the browser', async () => {
  const ask = { v: 1, type: 'request', id: 1, generation: 0, op: 'pace_facts', args: {}, timeout: 5 };
  const body = (question) =>
    `let first=true;input.on('line',line=>{if(first){first=false;send(${JSON.stringify(question)});return;}
const r=JSON.parse(line);finish({v:1,type:'result',ok:false,message:r.ok===true?r.result:String(r.code),summary:{}},1);});`;
  for (const [mode, question, paceFacts, answer] of [
    ['run', ask, async () => 'the facts', 'the facts'],
    ['profiles', ask, async () => 'the facts', 'the facts'],
    ['run', ask, undefined, 'processing_failed'],
    ['check', ask, async () => 'the facts', null],
    ['enroll', ask, async () => 'the facts', null],
    ['run', { ...ask, generation: 1 }, async () => 'the facts', null],
    ['run', { ...ask, args: { more: 1 } }, async () => 'the facts', null],
    ['profiles', { ...ask, op: 'processing_readiness' }, async () => 'the facts', null],
  ]) {
    const f = await fixture(body(question), undefined, { paceFacts });
    try {
      const outcome = await f.host.run(mode, f.bootstrap);
      assert.equal(outcome.transportValid, answer !== null, `${mode} ${JSON.stringify(question)}`);
      if (answer !== null) assert.equal(outcome.result.message, answer);
    } finally {
      await f.close();
    }
  }
});

test('the engine learns that the computer woke, and only while its work can span a sleep', async () => {
  const body = `input.on('line',line=>{const r=JSON.parse(line);if(r.type==='woke')finish({v:1,type:'result',ok:true,message:Object.keys(r).join()+(Math.abs(Date.now()-r.at)<60000),summary:{}});});setTimeout(()=>finish({v:1,type:'result',ok:true,message:'nothing',summary:{}}),600);`;
  for (const [mode, message] of [
    ['run', 'v,type,attrue'],
    ['check', 'nothing'],
  ]) {
    const f = await fixture(body);
    try {
      f.host.woke();
      const work = f.host.run(mode, f.bootstrap);
      f.host.woke();
      assert.equal((await work).result.message, message);
      f.host.woke();
    } finally {
      await f.close();
    }
  }
});

test('a run is asked to make way for a new version, and nothing else is', async () => {
  const body = `input.on('line',line=>{const r=JSON.parse(line);if(r.type==='make_way')finish({v:1,type:'result',ok:true,message:line,summary:{}});});setTimeout(()=>finish({v:1,type:'result',ok:true,message:'nothing',summary:{}}),600);`;
  for (const [mode, message] of [
    ['run', '{"v":1,"type":"make_way"}'],
    ['check', 'nothing'],
  ]) {
    const f = await fixture(body);
    try {
      const work = f.host.run(mode, f.bootstrap);
      f.host.makeWay();
      assert.equal((await work).result.message, message);
    } finally {
      await f.close();
    }
  }
});

test('a sleep costs a time limit one second at most', (t) => {
  const pieces = [];
  t.mock.method(globalThis, 'setTimeout', (work, time) => pieces.push([work, time]));
  let expired = 0;
  const limit = new AwakeLimit(20_500, () => expired++);
  // Ten hours asleep: the piece that was counted ends at once, and the rest is left.
  pieces.shift()[0]();
  assert.equal(expired, 0);
  assert.ok(limit.remaining() > 19_400);
  let counted = 1000;
  while (pieces.length > 0) {
    const [work, time] = pieces.shift();
    assert.ok(time <= 1000);
    counted += time;
    work();
  }
  assert.deepEqual([counted, expired, limit.remaining()], [20_500, 1, 0]);
});

test('an end and an event reach the app only with known names', { timeout: 20_000 }, async () => {
  const run = async (body) => {
    const told = [];
    const f = await fixture(`input.once('line',()=>{${body}});`, undefined, { event: (...news) => told.push(news) });
    try {
      return { ...(await f.host.run('run', f.bootstrap)), told };
    } finally {
      await f.close();
    }
  };
  const end = (situation) => `finish(${JSON.stringify({ ...result, ok: false, situation })},1);`;
  assert.equal((await run(end('disk_full'))).result.situation, 'disk_full');
  assert.equal((await run(end('some_new_name'))).transportValid, false);
  const unread = (misfit) => run(`finish(${JSON.stringify({ ...result, ok: false, situation: 'server_unread', misfit })},1);`);
  assert.equal((await unread('JobStatusResponse.state:enum')).result.misfit, 'JobStatusResponse.state:enum');
  assert.equal((await unread('what stood there')).transportValid, false);
  const event = (more) => `send(${JSON.stringify({ v: 1, type: 'event', level: 'info', message: 'm', ...more })});finish(${JSON.stringify(result)});`;
  assert.deepEqual((await run(event({ news: 'photo_sent', count: 2 }))).told, [['info', 'm', { news: 'photo_sent', count: 2 }]]);
  assert.equal((await run(event({ news: 'some_new_name' }))).transportValid, false);
  assert.equal((await run(event({ count: 2 }))).transportValid, false);
  // It ended without a word.
  const gone = await run(`process.stderr.write(${JSON.stringify(`${JSON.stringify({ v: 1, type: 'panic', place: 'engine/src/a.rs:12', thread: 'main' })}\n`)});process.exit(101);`);
  assert.equal(gone.result.situation, 'engine_ended');
  assert.deepEqual(gone.told, [['error', 'The engine broke down at engine/src/a.rs:12 in the thread main.']]);
});

test('claim waits reach the app only with known reasons during a campaign', { timeout: 20_000 }, async () => {
  for (const [mode, reason, admitted] of [
    ['run', 'claim_not_due', true],
    ['run', 'arbitrary_reason', false],
    ['check', 'claim_not_due', false],
  ]) {
    const waits = [];
    const f = await fixture(
      `input.once('line',()=>{send({v:1,type:'claim_wait',reason:${JSON.stringify(reason)}});send({v:1,type:'claim_wait',reason:null});finish(${JSON.stringify(result)});});`,
      undefined,
      { claimWait: (value) => waits.push(value) },
    );
    try {
      const outcome = await f.host.run(mode, f.bootstrap);
      assert.equal(outcome.transportValid, admitted);
      assert.deepEqual(waits, admitted ? [reason, null] : []);
    } finally {
      await f.close();
    }
  }
});

test(
  'a late operator stop preserves a validated successful campaign result',
  { timeout: 20_000 },
  async () => {
    const f = await fixture(
      `input.on('line',line=>{const request=JSON.parse(line);
if(request.type==='stop'){finish({v:1,type:'result',ok:true,message:'Campaign completed.',summary:{campaigns:1}});return;}
send({v:1,type:'event',level:'info',message:'Campaign is settling.'});});`,
      undefined,
      { endings: 'word', event: (_level, message) => {
        if (message === 'Campaign is settling.') void f.host.stop();
      } },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.stopped, true);
      assert.equal(outcome.transportValid, true);
      assert.equal(outcome.exitCode, 0);
      assert.equal(outcome.result.ok, true);
      assert.equal(outcome.result.message, 'Campaign completed.');
    } finally {
      await f.close();
    }
  },
);

test(
  'a cancelled replacement replies in its requested generation without browser mutation, also by the word',
  { timeout: 20_000 },
  async () => {
    const calls = [];
    const f = await fixture(
      `let stage=0, timer;input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){send({v:1,type:'request',id:1,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===1){send({v:1,type:'event',level:'info',message:'Ready for cancellation.'});}
else if(r.type==='stop'){send({v:1,type:'request',id:2,generation:2,op:'replace',args:{previous_generation:1},timeout:.2});timer=setTimeout(()=>finish({v:1,type:'result',ok:false,message:'Missing replacement cancellation.',summary:{}}),600);}
else if(r.id===2){clearTimeout(timer);finish({v:1,type:'result',ok:false,message:!r.ok&&r.code==='cancelled'?'Replacement cancellation acknowledged.':'Unexpected replacement reply.',summary:{}});}});`,
      undefined,
      {
        endings: 'word',
        browser: async (request) => {
          calls.push(request.id);
          return 'ready';
        },
        event: (_level, message) => {
          if (message === 'Ready for cancellation.') void f.host.stop();
        },
      },
    );
    try {
      const outcome = await f.host.run('run', f.bootstrap);
      assert.equal(outcome.result.message, 'Replacement cancellation acknowledged.');
      assert.equal(outcome.transportValid, true);
      assert.deepEqual(calls, [1]);
    } finally {
      await f.close();
    }
  },
);

test(
  'Stop drains owned helper, discards late processing and permits bounded browser close, also by the word',
  { timeout: 20_000 },
  async () => {
    let pending;
    const processingStarted = new Promise((resolve) => {
      pending = resolve;
    });
    const closedSignals = [];
    const helper = `let count=0;input.on('line',line=>{const last=JSON.parse(line);if(++count===1)send({v:1,type:'response',id:last.id,generation:0,ok:true,result:'ready'});else setTimeout(()=>send({v:1,type:'response',id:last.id,generation:0,ok:true,result:'late'}),250);});`;
    const body = `let stage=0, stops=0;
input.on('line',line=>{const r=JSON.parse(line);if(stage++===0){if(process.argv[2]==='check'){finish(${JSON.stringify(result)});return;}send({v:1,type:'request',id:1,generation:0,op:'processing_readiness',args:{},timeout:1});}
else if(r.id===1){send({v:1,type:'request',id:2,generation:1,op:'begin',args:{profile:'fixture_profile'},timeout:1});}
else if(r.id===2){send(${JSON.stringify(progressFrame)});send({v:1,type:'event',level:'info',message:'Processing pending.'});send({v:1,type:'request',id:3,generation:0,op:'processing_readiness',args:{},timeout:2});}
else if(r.type==='stop'){if(r.v!==1||Object.keys(r).length!==2||++stops!==1) process.exit(2);send({v:1,type:'request',id:4,generation:1,op:'close',args:{},timeout:1});}
else if(r.id===4){if(stops!==1||r.ok!==true||r.result!=='closed')process.exit(2);finish({v:1,type:'result',ok:false,message:'Stopped with recovery preserved.',summary:{}},130);}});`;
    const f = await fixture(body, helper, {
      endings: 'word',
      event: (_level, message) => {
        if (message === 'Processing pending.') pending();
      },
      browser: async (request, signal) => {
        if (request.op === 'close') closedSignals.push(signal.aborted);
        return request.op === 'begin' ? 'ready' : 'closed';
      },
    });
    try {
      const work = f.host.run('run', f.bootstrap);
      await processingStarted;
      const stopping = f.host.stop();
      const stoppingAgain = f.host.stop();
      assert.equal(f.host.busy, true);
      await stopping;
      await stoppingAgain;
      const outcome = await work;
      assert.equal(outcome.stopped, true);
      assert.equal(outcome.result.ok, false);
      assert.equal(outcome.transportValid, true);
      assert.deepEqual(closedSignals, [false]);
      assert.equal(f.progress.at(-1)?.human, 1);
      assert.equal(outcome.exitCode, 130);
      assert.equal(f.host.busy, false);
      assert.equal((await f.host.run('check', f.bootstrap)).result.ok, true);
    } finally {
      await f.close();
    }
  },
);

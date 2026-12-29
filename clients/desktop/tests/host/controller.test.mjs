import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFile, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import {
  claimWaitMessage,
  deferred,
  electron,
  emptyState,
  fixture,
  parseCommand,
  preservedProgress,
  profiles,
  recovery,
  settled,
} from './controller-world.mjs';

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
    { type: 'preferences', changes: { theme: 'dark' } },
  ])
    assert.throws(() => parseCommand(invalid), { code: 'protocol' });
});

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

test('native claim wait reports server access in the workspace and Activity', async () => {
  const f = await fixture();
  const nativeWait = 'Archive still unavailable.';
  try {
    f.controller.state.run.phase = 'starting';
    f.controller.engine.options.claimWait('claim_archive_unavailable');
    const message = f.controller.state.run.message;
    assert.match(message, /photo archive is unavailable/);
    assert.equal(f.controller.state.activity.at(-1).message, message);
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
    assert.deepEqual(opened, ['https://server.example/app/gallery']);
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
      assert.deepEqual(await f.controller.execute(command), { ok: false, message: guidance, code: 'browser_quarantined' });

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
          assert.deepEqual(await f.controller.execute(command), { ok: false, message: expected, code: 'busy' });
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
        code: 'busy',
      });
    loaded.resolve();
    await settled(f.controller);
    assert.equal(f.controller.busy, false);
    assert.equal(f.controller.browser.quarantined, true);
    assert.deepEqual(await f.controller.execute(commands[0]), { ok: false, message: guidance, code: 'browser_quarantined' });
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

test('the number to compare shows while this computer waits, and giving up leaves the connection as it was', async () => {
  const f = await fixture({ selectedProfile: 'alpha_profile' });
  const { controller } = f;
  const digits = async (wanted) => {
    for (let left = 1000; controller.state.connection.digits !== wanted; left--) {
      if (!left) assert.fail(`the number ${wanted} did not come`);
      await delay(10);
    }
  };
  try {
    await f.refresh();
    const enroll = { type: 'enroll', code: 'nas.home:8081', name: '거실 PC' };
    assert.equal((await controller.execute({ type: 'stop-enroll' })).ok, false);
    assert.equal((await controller.execute(enroll)).ok, true);
    await digits('042917');
    assert.equal(controller.state.connection.phase, 'enrolling');
    assert.equal((await controller.execute({ type: 'stop-enroll' })).ok, true);
    await settled(controller);
    // The engine learns that the owner gave up and did not only close the app, once there is a request.
    const kept = (end) => join(dirname(f.storage.bootstrapDefault), `connection-request.${end}`);
    assert.equal(existsSync(kept('stopped')), false);
    await writeFile(kept('json'), '{}', { mode: 0o600 });
    assert.equal((await controller.execute(enroll)).ok, true);
    await digits('042917');
    assert.equal((await controller.execute({ type: 'stop-enroll' })).ok, true);
    assert.equal(controller.state.connection.givingUp, true);
    assert.equal(existsSync(kept('stopped')), true);
    await settled(controller);
    assert.equal(controller.state.connection.givingUp, undefined);
    await rm(kept('stopped'));
    await rm(kept('json'));
    // Another server does not answer: why is told, and the connection of before goes on.
    await writeFile(join(f.root, 'away'), '');
    assert.equal((await controller.execute({ ...enroll, code: '집 서버' })).ok, true);
    await settled(controller);
    await rm(join(f.root, 'away'));
    assert.deepEqual([controller.state.connection.phase, controller.state.connection.refusal], ['ready', 'server_lost']);
    // It looked at the server that it still has.
    assert.deepEqual([controller.state.connection.phase, controller.state.connection.digits], ['ready', undefined]);
    // Closed while it waits, the app goes on with the same request when it starts again.
    await writeFile(join(dirname(f.storage.bootstrapDefault), 'connection-request.json'), '{}', { mode: 0o600 });
    await controller.initialize();
    await digits('042917');
    await writeFile(join(f.root, 'accepted'), '');
    await settled(controller);
    assert.equal(controller.state.connection.phase, 'ready');
    assert.deepEqual(await f.invocations(), ['profiles', ...Array(4).fill(['enroll', 'profiles']).flat()]);
  } finally {
    await f.close();
  }
  // After a power cut the server may be there later than the app.
  const cut = await fixture({ selectedProfile: 'alpha_profile' });
  try {
    const { connection } = cut.controller.state;
    const kept = join(dirname(cut.storage.bootstrapDefault), 'connection-request.json');
    await writeFile(join(cut.root, 'away'), '');
    await writeFile(kept, '{}', { mode: 0o600 });
    await cut.controller.initialize();
    await settled(cut.controller);
    assert.deepEqual([connection.phase, connection.asksOn], ['error', true]);
    await rm(join(cut.root, 'away'));
    await writeFile(join(cut.root, 'accepted'), '');
    await cut.controller.execute({ type: 'check-connection' });
    await settled(cut.controller);
    assert.equal(connection.phase, 'ready');
    // The engine has put the answered request away.
    await rm(kept);
    await cut.controller.execute({ type: 'check-connection' });
    await settled(cut.controller);
    assert.equal(connection.asksOn, false);
    assert.deepEqual((await cut.invocations()).filter((mode) => mode !== 'profiles'), ['enroll', 'enroll', 'check']);
  } finally {
    await cut.close();
  }
  for (const wrong of [{ code: '' }, { code: ' ' }, { code: 'a\nb' }, { name: ' ' }, { name: 'x\n' }])
    assert.throws(() => parseCommand({ type: 'enroll', code: 'nas.home:8081', name: 'PC', ...wrong }));
});

test('who was chosen last is still chosen when the app opens again', async () => {
  const f = await fixture({ current: null });
  try {
    await f.refresh();
    const { controller, storage } = f;
    assert.equal(controller.state.mode, 'one');
    assert.equal((await controller.execute({ type: 'set-mode', mode: 'all' })).ok, true);
    assert.equal(storage.load().everybody, true);
    const [{ username }] = controller.state.profiles;
    assert.equal((await controller.execute({ type: 'select-profile', username })).ok, true);
    const { everybody, selectedProfile } = storage.load();
    assert.deepEqual([everybody, selectedProfile], [false, username]);
  } finally {
    await f.close();
  }
  const again = await fixture({ current: null, everybody: true });
  try {
    await again.refresh();
    assert.equal(again.controller.state.mode, 'all');
  } finally {
    await again.close();
  }
});

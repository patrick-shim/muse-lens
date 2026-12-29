import assert from 'node:assert/strict';
import { test } from 'node:test';
import { lstat, mkdir, readdir, readFile, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { assertPrivate } from './system.mjs';
import {
  catalog,
  deferred,
  fixture,
  preservedProgress,
  profiles,
  readPrivate,
  recovery,
  settled,
  writePrivate,
} from './controller-world.mjs';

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
      // The server could not be asked, which is no end of the work.
      ['needs_attention', 'paused', pending],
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
          message: status === pending ? pending : `${status} ${switchGuidance}`,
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
            assert.equal(`${f.controller.state.run.message} `.startsWith(`${nextStatus} `), true);
            if (nextStatus === pending) {
              assert.equal(f.controller.state.run.message, pending);
            } else if (canSave) {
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

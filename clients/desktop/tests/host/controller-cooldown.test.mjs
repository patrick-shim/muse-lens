import assert from 'node:assert/strict';
import { test } from 'node:test';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { setTimeout as delay } from 'node:timers/promises';
import {
  ClientFault,
  catalog,
  fixture,
  profiles,
  recovery,
  settled,
  writePrivate,
} from './controller-world.mjs';
import { ofScripts } from './system.mjs';

const { unchosen } = await ofScripts('src/host/base/chosen.ts');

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

test('an engine that dies after Instagram asked for a break still keeps the break', async (t) => {
  const clock = cooldownClock(t);
  for (const [response, wait] of [[{ source: 'network' }, 8 * clock.hour], [null, undefined]]) {
    const f = await fixture({ current: recovery, runResults: [{ fixtureDies: true }], rateLimitResponse: response });
    try {
      await f.refresh();
      assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
      await settled(f.controller);
      const { retryAt, situation } = f.controller.state.run;
      assert.equal(retryAt && Date.parse(retryAt) - Date.now(), wait);
      if (!response) assert.equal(situation, 'engine_ended');
    } finally {
      await f.close();
    }
  }
});

test('what could not be read because its page broke down is told as that', async () => {
  for (const [situation, pageLost, told] of [
    ['posts_unread', true, 'page_ended'],
    ['list_unread', true, 'page_ended'],
    ['posts_unread', false, 'posts_unread'],
    ['network_away', true, 'network_away'],
    ['sign_in', true, 'sign_in'],
  ]) {
    const f = await fixture({ current: recovery, runResults: [{ fixtureEnds: situation }], pageLost });
    try {
      await f.refresh();
      assert.equal((await f.controller.execute({ type: 'resume' })).ok, true);
      await settled(f.controller);
      assert.equal(f.controller.state.run.situation, told);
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

test('the owner can make the rests after a limit longer, and each further one stays longer', async (t) => {
  const clock = cooldownClock(t);
  let hours = 12;
  const f = await fixture({
    current: recovery,
    runResults: [rateLimited, rateLimited],
    live: { chosen: () => ({ ...unchosen, limit_rest_hours: hours }) },
  });
  try {
    await f.refresh();
    await f.controller.execute({ type: 'resume' });
    await settled(f.controller);
    assert.deepEqual(clock.waits(), [12 * clock.hour]);
    // It holds from the next rest on. The one that runs keeps its time.
    hours = 24;
    clock.advance(12 * clock.hour);
    await settled(f.controller);
    assert.deepEqual(clock.waits(), [48 * clock.hour]);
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

test('a wait goes on when the app itself puts a new page in the place of the old one', async (t) => {
  const clock = cooldownClock(t);
  const pause = { pace_limit: 1, pace_wait_seconds: 60 };
  for (const [ended, wait] of [
    [rateLimited, 8 * clock.hour],
    [pause, clock.hour / 60],
  ]) {
    const f = await fixture({ current: recovery, runResults: [ended, {}, ended] });
    const { browser } = f.controller;
    try {
      await f.refresh();
      await f.controller.execute({ type: 'resume' });
      await settled(f.controller);
      const dueAt = f.controller.state.run.retryAt;
      assert.ok(dueAt);
      // The owner takes the page over, and lets it go.
      browser.renew();
      await delay(0);
      assert.equal(f.controller.state.run.retryAt, dueAt);
      assert.equal(browser.contents.listenerCount('input-event'), 1);
      // The first run after the app opened gets a page of its own.
      const begin = browser.beginInvocation;
      browser.beginInvocation = () => {
        browser.renew();
        begin();
      };
      clock.advance(wait);
      await settled(f.controller);
      assert.equal(f.calls.begins, 2);
      assert.notEqual(f.controller.state.run.situation, 'paused');
      assert.equal(browser.contents.listenerCount('input-event'), 0);
    } finally {
      await f.close();
    }
  }
});

test('an engine that dies while it looks after the kept job costs no wait', async (t) => {
  const clock = cooldownClock(t);
  const f = await fixture({ current: recovery, runResults: [rateLimited, {}] });
  const path = join(f.root, 'catalog.json');
  try {
    await f.refresh();
    await f.controller.execute({ type: 'resume' });
    await settled(f.controller);
    const dueAt = f.controller.state.run.retryAt;
    writePrivate(path, { ...catalog(recovery), fixtureDies: true });
    clock.advance(8 * clock.hour);
    await settled(f.controller);
    assert.equal(f.calls.begins, 1);
    assert.equal(f.controller.state.run.retryAt, dueAt);
    assert.deepEqual(clock.waits(), [clock.hour / 4]);
    writePrivate(path, catalog(recovery));
    clock.advance(clock.hour / 4);
    await settled(f.controller);
    assert.equal(f.calls.begins, 2);
  } finally {
    await f.close();
  }
});

test('at the end of a rest a page that still loads is waited for, and what cannot go on calls the owner', async (t) => {
  const clock = cooldownClock(t);
  for (const [fault, begins, phase] of [
    [new ClientFault('busy'), 2, 'completed'],
    [new ClientFault('unavailable'), 1, 'needs_attention'],
  ]) {
    const f = await fixture({ current: recovery, runResults: [rateLimited, null] });
    const { browser, state } = f.controller;
    try {
      await f.refresh();
      await f.controller.execute({ type: 'resume' });
      await settled(f.controller);
      const { beginInvocation } = browser;
      browser.beginInvocation = () => {
        browser.beginInvocation = beginInvocation;
        throw fault;
      };
      clock.advance(8 * clock.hour);
      await settled(f.controller);
      assert.equal(f.calls.begins, 1);
      assert.equal(state.run.retryAt !== undefined, begins === 2);
      clock.advance(clock.hour);
      await settled(f.controller);
      assert.equal(f.calls.begins, begins);
      assert.equal(state.run.phase, phase);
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

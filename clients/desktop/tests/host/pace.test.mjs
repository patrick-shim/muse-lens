/** The shared pace in the browser and in the real controller. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { PaceFacts, again, app, everyProfile, hour, job, minute, paceWait, paused, savedWait } from './pace-world.mjs';

test('a wait of the server ends by itself for one and for all profiles', async (t) => {
  for (const current of [job, everyProfile])
    for (const reason of ['pace_limit', 'pace_rest', 'app_update']) {
      const a = app(t, { current, results: [paused(reason, 1_234), null] });
      await a.open();
      await a.resume();
      assert.equal(a.controller.state.run.phase, 'paused');
      assert.equal(a.controller.state.run.message, 'The engine said so.');
      assert.equal(a.left(), 1_234_000);
      assert.equal((await a.controller.execute({ type: 'resume' })).ok, false);
      await a.time.advance(1_233_000);
      assert.equal(a.runs().length, 1);
      await a.time.advance(minute);
      await a.settle();
      assert.deepEqual(a.runs()[1], again(current));
      assert.equal(a.controller.state.run.phase, 'completed');
      assert.equal(a.kept(), null);
      await a.controller.close();
    }
});

test('a wait whose work another computer took over ends, and the owner can read why', async (t) => {
  for (const taken of [null, { ...job, disposition: 'cancelled' }]) {
    const a = app(t, { results: [paused('pace_rest', 1_234)] });
    await a.open();
    await a.resume();
    assert.equal(a.left(), 1_234_000);
    a.state.current = taken;
    await a.time.advance(1_240_000);
    await a.settle();
    assert.equal(a.runs().length, 1);
    assert.equal(a.controller.state.run.retryAt, undefined);
    const told = a.controller.state.activity.filter(({ news }) => news === 'wait_taken');
    assert.equal(told.length, 1);
  }
  // What only failed is no work of somebody else.
  const a = app(t, { results: [paused('pace_rest', 1_234)] });
  await a.open();
  await a.resume();
  a.state.current = { ...job, disposition: 'blocked' };
  await a.time.advance(1_240_000);
  await a.settle();
  assert.ok(a.controller.state.activity.every(({ news }) => news !== 'wait_taken'));
});

test('a rest calls nobody: from the first word on it is a wait with its end', async (t) => {
  const { viewFromState } = await import('../../out/test/engine-view.mjs');
  const { Alarms } = await import('../../out/test/alarms.mjs');
  /** What every change says, as `main.ts` would notify of it. */
  const notified = (told) => {
    const notices = [];
    const alarms = new Alarms((notice) => notices.push(notice));
    for (const state of told) alarms.look(viewFromState(state));
    return notices;
  };
  /** Longer than the 35 ms in which changes are gathered. */
  const shown = async ({ idle }) => {
    for (let i = 0; i < 5; i++) await idle();
  };
  /** The engine takes its time, so what is told meanwhile reaches the screens. */
  const slowly = ({ state, time }, first = () => {}) => {
    const { run } = state;
    state.told.length = 0;
    state.run = async (...all) => {
      first();
      await shown(time);
      return run(...all);
    };
  };
  for (const [current, wait] of [
    ...['pace_limit', 'pace_rest', 'app_update'].flatMap((reason) => [job, everyProfile].map((current) => [current, paused(reason, 900)])),
    [job, paused('pace_slow_down', 8 * 3_600, { rate_limit_browser_response: 1 })],
  ]) {
    const a = app(t, { current, results: [wait] });
    await a.open();
    slowly(a);
    await a.resume();
    await shown(a.time);
    assert.ok(a.state.told.some(({ run }) => run.phase === 'starting'));
    assert.deepEqual(notified(a.state.told), []);
    assert.ok(!a.state.told.some(({ run }) => run.phase === 'needs_attention'));
    assert.equal(viewFromState(a.controller.state).run.state, 'waiting');
    await a.controller.close();
  }
  // Work that cannot go on by itself after all still calls the owner, once.
  const lost = app(t, { results: [paused('pace_rest', 900)] });
  await lost.open();
  slowly(lost, () => (lost.state.current = { ...job, disposition: 'needs_attention' }));
  await lost.resume();
  await shown(lost.time);
  assert.equal(lost.controller.state.run.phase, 'needs_attention');
  assert.equal(notified(lost.state.told).length, 1);
  await lost.controller.close();
});

test('after a 429 the server decides the time and one profile goes on alone', async (t) => {
  const limited = (seconds) =>
    paused('pace_slow_down', seconds, { rate_limit_browser_response: 1 });
  const a = app(t, {
    results: [limited(8 * 3_600), limited(16 * 3_600), paused('pace_stopped', undefined)],
  });
  await a.open();
  await a.resume();
  assert.equal(a.left(), 8 * hour);
  assert.match(a.controller.state.run.message, /HTTP 429/);
  await a.time.advance(8 * hour + minute);
  await a.settle();
  assert.equal(a.runs().length, 2);
  assert(a.left() > 15 * hour);
  await a.time.advance(16 * hour + minute);
  await a.settle();
  assert.equal(a.runs().length, 3);
  assert.equal(a.controller.state.run.retryAt, undefined);
  assert.equal(a.controller.state.run.phase, 'needs_attention');
  assert.equal(a.controller.state.run.message, 'The engine said so.');
  assert.equal(a.kept(), null);
  await a.controller.close();

  const all = app(t, { current: everyProfile, results: [limited(8 * 3_600)] });
  await all.open();
  await all.resume();
  assert.equal(all.controller.state.run.retryAt, undefined);
  assert.match(all.controller.state.run.message, /Resume is possible after/);
  await all.time.advance(9 * hour);
  assert.equal(all.runs().length, 1);
  await all.controller.close();
});

test('a new pause of the server on an automatic resume waits again without using a try', async (t) => {
  const a = app(t, {
    results: [paused('pace_limit', 700), ...Array(4).fill(paused('pace_rest', 900)), null],
  });
  await a.open();
  await a.resume();
  for (let run = 2; run <= 6; run++) {
    await a.time.advance(16 * minute);
    await a.settle();
    assert.equal(a.runs().length, run);
  }
  assert.equal(a.controller.state.run.phase, 'completed');
  await a.controller.close();
});

test('a wait goes on after Quit, also when it ended meanwhile', async (t) => {
  for (const [away, reason, current] of [
    [hour, 'pace_slow_down', job],
    [9 * hour, 'pace_slow_down', job],
    [hour, 'pace_rest', everyProfile],
  ]) {
    const first = app(t, { current, results: [paused(reason, 8 * 3_600)] });
    await first.open();
    await first.resume();
    await first.controller.close();
    assert.equal(first.kept().reason, reason);
    first.time.sleep(away);
    const second = app(t, { current, files: first.state.files, results: [null] });
    await second.open();
    if (away < 8 * hour) {
      assert.equal(second.runs().length, 0);
      assert.equal(second.left(), 8 * hour - away);
      // The app may close again before the time.
      await second.time.advance(8 * hour - away - minute);
      assert.equal(second.runs().length, 0);
      await second.time.advance(2 * minute);
      await second.settle();
    }
    assert.deepEqual(second.runs(), [again(current)]);
    assert.equal(second.kept(), null);
    await second.controller.close();
  }
});

test('an app without the network keeps the saved wait and asks again', async (t) => {
  const first = app(t, { results: [paused('pace_rest', 3_600)] });
  await first.open();
  await first.resume();
  await first.controller.close();
  const second = app(t, { files: first.state.files, results: [null] });
  second.state.offline = true;
  await second.open();
  assert.equal(second.left(), hour);
  assert.notEqual(second.kept(), null);
  second.state.offline = false;
  await second.time.advance(hour + 20 * minute);
  await second.settle();
  assert.equal(second.runs().length, 1);
  await second.controller.close();
});

test('another job, a failed job and a broken wait never start after a restart', async (t) => {
  for (const change of [
    (a) => (a.state.current = { ...job, job_id: randomUUID() }),
    (a) => (a.state.current = { ...job, disposition: 'needs_attention' }),
    (a) => (a.state.current = null),
    (a) => {
      const name = join('/operations', 'desktop-state.json');
      const saved = JSON.parse(a.state.files.get(name));
      a.state.files.set(name, JSON.stringify({ ...saved, wait: { ...saved.wait, attempts: 9 } }));
    },
  ]) {
    const first = app(t, { results: [paused('pace_rest', 3_600)] });
    await first.open();
    await first.resume();
    await first.controller.close();
    first.state.files = new Map(first.state.files);
    change(first);
    const second = app(t, { current: first.state.current, files: first.state.files });
    await second.open();
    await second.time.advance(2 * hour);
    await second.settle();
    assert.equal(second.runs().length, 0);
    assert.equal(second.controller.state.run.retryAt, undefined);
    await second.controller.close();
  }
});

test('Stop ends every wait for good, and the browser ends only a wait after a 429', async (t) => {
  for (const [reason, act, ends] of [
    ['pace_limit', 'stop', true],
    ['pace_rest', 'stop', true],
    ['pace_slow_down', 'stop', true],
    ['pace_limit', 'input', false],
    ['pace_rest', 'input', false],
    ['pace_slow_down', 'input', true],
    ['pace_rest', 'navigate', false],
    ['pace_slow_down', 'navigate', true],
  ]) {
    const a = app(t, { results: [paused(reason, 3_600)] });
    await a.open();
    await a.resume();
    if (act === 'stop') await a.controller.execute({ type: 'stop' });
    else if (act === 'input') a.contents.emit('input-event', {}, { type: 'mouseDown' });
    else await a.controller.execute({ type: act, address: 'fixture_profile' });
    await a.settle();
    assert.equal(a.controller.state.run.retryAt === undefined, ends, `${reason} ${act}`);
    assert.equal(a.kept() === null, ends);
    await a.controller.close();
    assert.equal(a.kept() === null, ends, 'and also after Quit');
  }
});

test('Quit just after the first wait of a new run keeps it', async (t) => {
  const first = app(t, { current: null, results: [paused('pace_rest', 3_600)] });
  await first.open();
  first.controller.state.mode = 'all';
  const { run } = first.state;
  let looking;
  first.state.run = async (mode, ...more) => {
    if (mode === 'run') first.state.current = everyProfile;
    else if (first.runs().length) await new Promise((done) => (looking = done));
    return run(mode, ...more);
  };
  assert.equal((await first.controller.execute({ type: 'start' })).ok, true);
  while (!looking) await first.time.idle();
  const closing = first.controller.close();
  looking();
  await closing;
  const second = app(t, { current: everyProfile, files: first.state.files, results: [null] });
  await second.open();
  await second.time.advance(hour + minute);
  await second.settle();
  assert.deepEqual(second.runs(), [again(everyProfile)]);
  await second.controller.close();
});

test('a long limit after a 429 is no mere pause', async (t) => {
  const limited = paused('pace_limit', 60_000, { rate_limit_browser_response: 1 });
  const all = app(t, { current: everyProfile, results: [limited] });
  await all.open();
  await all.resume();
  assert.equal(all.controller.state.run.retryAt, undefined);
  await all.controller.close();
});

test('a rest that began while the clock was a day ahead ends when it should, and says so', async (t) => {
  for (const reason of ['pace_limit', 'pace_rest', 'pace_slow_down'])
    for (const closed of [false, true]) {
      const files = new Map();
      const results = [paused(reason, 1_800, reason === 'pace_slow_down' ? { rate_limit_browser_response: 1 } : {}), null];
      let a = app(t, { files, results });
      a.time.sleep(26 * hour);
      await a.open();
      await a.resume();
      await a.time.advance(10 * minute);
      if (closed) {
        await a.controller.close();
        a.time.ends();
        a.time.putBack(26 * hour);
        a = app(t, { files, current: a.state.current, results: a.state.results });
        await a.open();
      } else {
        a.time.putBack(26 * hour);
        await a.time.advance(minute);
      }
      const left = closed ? 20 * minute : 19 * minute;
      assert.ok(Math.abs(a.left() - left) < 1_000, `${reason}, ${closed}: ${a.left()}`);
      await a.time.advance(left - minute);
      assert.equal(a.state.results.length, 1, 'it went on too early');
      await a.time.advance(2 * minute);
      await a.settle();
      assert.deepEqual(a.state.results, []);
      await a.controller.close();
      a.time.ends();
    }
});

test('the computer may sleep during a wait', async (t) => {
  const a = app(t, { results: [paused('pace_slow_down', 8 * 3_600), null] });
  await a.open();
  await a.resume();
  a.time.sleep(9 * hour);
  await a.time.advance(minute);
  await a.settle();
  assert.equal(a.runs().length, 2);
  await a.controller.close();
});

test('signed out, stopped and contradictory results start nothing', async (t) => {
  for (const result of [
    { login_required: 1 },
    { restricted: 1 },
    paused('pace_stopped'),
    { pace_wait_seconds: 700 },
    paused('pace_rest'),
    paused('pace_stopped', 700),
    paused('pace_rest', 700, { pace_limit: 1 }),
    paused('pace_rest', 700, { something_else: 1 }),
    paused('pace_rest', 700, { outcome: { stopped: true } }),
    paused('pace_rest', 700, { outcome: { transportValid: false } }),
    paused('pace_rest', 700, { outcome: { exitCode: 2 } }),
  ]) {
    const a = app(t, { results: [result] });
    await a.open();
    await a.resume();
    assert.equal(a.controller.state.run.retryAt, undefined, JSON.stringify(result));
    await a.time.advance(30 * hour);
    assert.equal(a.runs().length, 1);
    await a.controller.close();
  }
});

test('a 429 outside of a run is told to the server at once', async (t) => {
  const a = app(t, { results: [paused('pace_rest', 3_600)] });
  await a.open();
  const before = a.state.calls.length;
  a.controller.slowedDown();
  a.controller.slowedDown();
  await a.time.advance(5_000);
  await a.settle();
  assert.deepEqual(a.state.calls.slice(before), ['profiles']);
  await a.resume();
  // Also during a wait, which goes on.
  const left = a.left();
  a.controller.browser.lastSlowDown = { at_ms: Date.now(), retry_after_at_ms: null };
  a.controller.slowedDown();
  await a.time.advance(5_000);
  await a.settle();
  assert.deepEqual(a.state.calls.slice(before + 3), ['profiles']);
  assert.equal(a.left(), left - 5_000);
  // The words of the answer are for the owner, and tell the server nothing new.
  a.controller.slowedDown('Please wait');
  await a.time.advance(5_000);
  assert.equal(a.state.calls.length, before + 4);
  const refusal = { at: a.controller.state.refused.at, source: 'page', said: 'Please wait' };
  assert.deepEqual(a.controller.state.refused, refusal);
  // And it is not forgotten when the app closes first.
  await a.controller.close();
  const reopened = app(t, { files: a.state.files, results: [null] });
  assert.deepEqual(
    reopened.controller.browser.lastSlowDown,
    a.controller.browser.lastSlowDown,
  );
  assert.deepEqual(reopened.controller.state.refused, refusal);
  // An earlier version of the app kept only the time.
  const file = join('/operations', 'desktop-state.json');
  const { refused, ...earlier } = JSON.parse(a.state.files.get(file));
  assert.deepEqual(refused, refusal);
  await reopened.open();
  await reopened.time.advance(2 * hour);
  await reopened.settle();
  assert.equal(reopened.runs().length, 1, 'one timer only');
  await reopened.controller.close();
  const updated = app(t, { files: new Map([[file, JSON.stringify(earlier)]]), results: [null] });
  assert.deepEqual(updated.controller.state.refused, { at: earlier.slowDown.at_ms, source: 'page' });
  await updated.controller.close();
});

test('the browser counts only what the owner does and says who is signed in', async (t) => {
  let jar = [];
  let told = 0;
  let tick = 0;
  t.mock.method(performance, 'now', () => tick);
  const facts = new PaceFacts(
    { cookies: { get: async () => jar } },
    () => told++,
  );
  const read = async () => JSON.parse(await facts.read(7));
  const start = await read();
  assert.deepEqual(
    { ...start, session: '' },
    { v: 1, session: '', login: null, requests: 7, failed: 0, by_hand: 0, slow_down: null, unreachable: false, page_lost: false },
  );
  const site = 'https://www.instagram.com';
  facts.page(`${site}/one/`, true);
  facts.page(`${site}/one/?again=1`, true);
  facts.page(`${site}/two/`, false);
  facts.page(`${site}/three/`, true);
  facts.page('https://example.com/four/', true);
  facts.page('about:blank', true);
  assert.equal((await read()).by_hand, 2);
  for (tick of [10_000, 11_000, 12_999, 13_001]) facts.scrolled(`${site}/three/`);
  facts.scrolled('https://example.com/');
  assert.equal((await read()).by_hand, 4);

  const cookies = (sessionid, ds_user_id) =>
    Object.entries({ sessionid, ds_user_id }).map(([name, value]) => ({ name, value }));
  for (const [cookie, login] of [
    [cookies('secret', '123'), '123'],
    [cookies('', '123'), null],
    [cookies('secret', 'name'), null],
    [cookies('secret', '0'), null],
  ]) {
    jar = cookie;
    const text = await facts.read(0);
    assert.equal(JSON.parse(text).login, login);
    assert(!text.includes('secret'));
  }

  const answer = { statusCode: 429, url: `${site}/graphql/query`, resourceType: 'xhr' };
  for (const other of [
    { statusCode: 200 },
    { url: `${site}/logging/` },
    { url: 'https://example.com/api/' },
    { resourceType: 'image' },
  ])
    facts.answered({ ...answer, ...other });
  assert.equal(told, 0);
  facts.answered({ ...answer, responseHeaders: { 'Retry-After': ['60'] } });
  facts.answered({ ...answer, url: `${site}/one/`, resourceType: 'mainFrame' });
  assert.equal(told, 2);
  const { slow_down, failed } = await read();
  assert.equal(failed, 2);
  assert(slow_down.retry_after_at_ms - slow_down.at_ms > 50_000);
});

test('only failed requests that load posts or a page count as failed', async () => {
  const facts = new PaceFacts({ cookies: { get: async () => [] } }, () => {});
  const site = 'https://www.instagram.com';
  const load = { url: `${site}/graphql/query`, resourceType: 'xhr' };
  const failed = async () => JSON.parse(await facts.read(0)).failed;
  // Photos and statistics fail without hiding a post.
  for (const other of [
    { ...load, url: `${site}/logging/` },
    { ...load, url: 'https://scontent.cdninstagram.com/api/photo' },
    { ...load, resourceType: 'image' },
  ]) {
    facts.answered({ ...other, statusCode: 500 });
    facts.unanswered({ ...other, error: 'net::ERR_CONNECTION_REFUSED' });
  }
  facts.answered({ ...load, statusCode: 200 });
  facts.unanswered({ ...load, error: 'net::ERR_ABORTED' });
  facts.unanswered({ ...load, error: 'net::ERR_BLOCKED_BY_CLIENT' });
  assert.equal(await failed(), 0);
  facts.answered({ ...load, statusCode: 500 });
  facts.answered({ ...load, statusCode: 429 });
  facts.unanswered({ ...load, error: 'net::ERR_INTERNET_DISCONNECTED' });
  assert.equal(await failed(), 3);
});

test('pace facts and saved waits are closed', () => {
  assert.deepEqual(paceWait({ rate_limit_photo: 1 }), {
    wait: null,
    rest: { rate_limit_photo: 1 },
  });
  assert.equal(paceWait({ pace_rest: 2, pace_wait_seconds: 5 }), undefined);
  const wait = {
    dueAt: 5,
    attempts: 0,
    reason: null,
    profile: null,
    target: { campaignId: job.campaign_id, jobId: job.job_id },
    message: 'Text',
  };
  assert.deepEqual(savedWait({ ...wait, more: 1 }), wait);
  assert.deepEqual(savedWait({ ...wait, savedAt: 5 }), { ...wait, savedAt: 5 });
  // Of an app before this one, or not to be read.
  assert.deepEqual(savedWait({ ...wait, savedAt: 'x' }), wait);
  assert.deepEqual(savedWait({ ...wait, target: null }), { ...wait, target: null });
  for (const wrong of [
    null,
    'text',
    { ...wait, dueAt: 1.5 },
    { ...wait, dueAt: 9e15 },
    { ...wait, attempts: -1 },
    { ...wait, reason: 'other' },
    { ...wait, profile: 5 },
    { ...wait, target: { ...wait.target, jobId: '../job' } },
    { ...wait, target: undefined },
    { ...wait, message: 'x'.repeat(1_001) },
  ])
    assert.equal(savedWait(wrong), null);
});

test('only a page without an answer means that there is no way to Instagram', async () => {
  const facts = new PaceFacts({ cookies: { get: async () => [] } }, () => {});
  const away = async () => JSON.parse(await facts.read(0)).unreachable;
  const page = { url: 'https://www.instagram.com/p/a/', resourceType: 'mainFrame' };
  const data = { url: 'https://www.instagram.com/api/v1/a', resourceType: 'xhr' };
  facts.unanswered({ ...data, error: 'net::ERR_CONNECTION_RESET' });
  facts.unanswered({ ...page, error: 'net::ERR_ABORTED' });
  assert.equal(await away(), false);
  facts.unanswered({ ...page, error: 'net::ERR_INTERNET_DISCONNECTED' });
  assert.equal(await away(), true);
  // A refusal is an answer.
  facts.answered({ ...page, statusCode: 429, responseHeaders: {} });
  assert.equal(await away(), false);
});

test('a page that did not get all it asked for is no word about its post', async () => {
  const facts = new PaceFacts({ cookies: { get: async () => [] } }, () => {});
  const lost = async () => JSON.parse(await facts.read(0)).page_lost;
  const post = 'https://www.instagram.com/p/a/';
  const photo = { url: 'https://scontent.cdninstagram.com/v/a.jpg', resourceType: 'image' };
  facts.page(post, false);
  // What the page itself gave up, what this app holds back, and statistics.
  facts.unanswered({ ...photo, error: 'net::ERR_ABORTED' });
  facts.unanswered({ ...photo, error: 'net::ERR_BLOCKED_BY_CLIENT' });
  for (const resourceType of ['ping', 'xhr'])
    facts.unanswered({ url: 'https://www.instagram.com/logging/', resourceType, error: 'net::ERR_NETWORK_CHANGED' });
  // A filter keeps every page from this host for good, so it is no reason to try a post again.
  for (const error of ['NAME_NOT_RESOLVED', 'CONNECTION_REFUSED', 'ADDRESS_UNREACHABLE', 'BLOCKED_BY_ADMINISTRATOR'])
    facts.unanswered({ ...photo, error: `net::ERR_${error}` });
  // That a photo is not there is an answer.
  facts.answered({ ...photo, statusCode: 404, responseHeaders: {} });
  facts.unanswered({ ...photo, error: 'net::ERR_BLOCKED_BY_ORB' });
  assert.equal(await lost(), false);
  facts.unanswered({ ...photo, error: 'net::ERR_NETWORK_CHANGED' });
  assert.equal(await lost(), true);
  // The same post, at another of its photos.
  facts.page(`${post}?img_index=2`, false);
  assert.equal(await lost(), true);
  // The same post, opened again.
  facts.page(post, false, true);
  assert.equal(await lost(), false);
  // This host has answered, so its name was not always unknown.
  facts.unanswered({ ...photo, error: 'net::ERR_NAME_NOT_RESOLVED' });
  assert.equal(await lost(), true);
  // The next post has a page of its own.
  facts.page('https://www.instagram.com/p/b/', false);
  assert.equal(await lost(), false);
  // The way to Instagram is not gone because of one photo.
  assert.equal(JSON.parse(await facts.read(0)).unreachable, false);
});

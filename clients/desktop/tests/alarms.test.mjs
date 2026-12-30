import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { Alarms, causes } from '../out/test/alarms.mjs';
import { Health } from '../out/test/health.mjs';

const MINUTE = 60_000;
const fine = { parts: [], problems: [] };
const works = { state: 'working' };
const away = (trouble) => ({ parts: [], problems: [], trouble });
const problem = (kind, more = {}) => ({ kind, username: null, count: 1, at: null, ...more });

/** Looks every half minute, as the app does. */
function alarms(path) {
  const told = [];
  const alarm = new Alarms((notice) => told.push(notice), path);
  let now = 1_000_000_000;
  return {
    told,
    look: (view) => alarm.look(view, now),
    during(view, minutes) {
      for (let i = 0; i < minutes * 2; i++) alarm.look(view, (now += MINUTE / 2));
    },
    sleep: (minutes) => (now += minutes * MINUTE),
    at: () => now,
  };
}

test('what passes by itself is told only once it lasts, and once', () => {
  for (const trouble of ['server_away', 'server_starting', 'database_away']) {
    const a = alarms();
    a.during({ run: works, health: away(trouble) }, 25);
    a.during({ run: works, health: fine }, 5);
    a.during({ run: works, health: away(trouble) }, 25);
    assert.deepEqual(a.told, [], trouble);
    a.during({ run: works, health: away(trouble) }, 300);
    // The kind of trouble changes while the server comes back.
    a.during({ run: works, health: away('server_starting') }, 40);
    assert.equal(a.told.length, 1, trouble);
    assert.equal(a.told[0].screen, 'health');
    // Back for a moment is not over.
    a.during({ run: works, health: fine }, 10);
    a.during({ run: works, health: away(trouble) }, 60);
    assert.equal(a.told.length, 1);
    a.during({ run: works, health: fine }, 70);
    a.during({ run: works, health: away(trouble) }, 40);
    assert.equal(a.told.length, 2);
  }
});

test('a computer that slept saw no trouble meanwhile', () => {
  const a = alarms();
  a.during({ run: works, health: away('server_away') }, 1);
  a.sleep(600);
  a.during({ run: works, health: away('server_away') }, 5);
  assert.deepEqual(a.told, []);
});

test('problems of the server: only those that need the owner, each once, without a name', () => {
  const a = alarms();
  const problems = [
    problem('backup_overdue'),
    problem('server_disk_full'),
    problem('damaged_photos'),
    problem('damaged_photos', { username: 'demo_yuna' }),
    problem('failed_job', { username: 'demo_yuna' }),
    problem('failed_photos', { username: 'demo_yuna' }),
    problem('skipped_posts', { username: 'demo_yuna' }),
    problem('of_a_newer_server'),
  ];
  a.during({ run: works, health: { parts: [], problems } }, 600);
  assert.deepEqual(a.told.map(({ key }) => key).sort(), ['backup_overdue', 'damaged_photos', 'server_disk_full']);
  assert.doesNotMatch(JSON.stringify(a.told), /demo_|\{who\}|\{count\}/);
});

test('a problem from after this app is told when the server says so, in its words', () => {
  const a = alarms();
  const words = { label: '새 문제', title: '새로 생긴 문제입니다', text: '살펴봐 주세요.' };
  const problems = [problem('duplicates_wait', { said: { ...words, told_after: 30 } }), problem('only_shown', { said: words })];
  a.during({ run: works, health: { parts: [], problems } }, 20);
  assert.deepEqual(a.told, []);
  a.during({ run: works, health: { parts: [], problems } }, 60);
  assert.deepEqual(a.told, [{ key: 'duplicates_wait', title: words.title, body: words.text, screen: 'health' }]);
});

test('the check of the NAS is told once, and not beside a NAS that is away', () => {
  const failed = problem('archive_check_failed', { count: 2 });
  const beside = alarms();
  beside.during({ run: works, health: { parts: [], problems: [problem('archive'), failed] } }, 600);
  assert.deepEqual(beside.told.map(({ key }) => key), ['archive']);
  const alone = alarms();
  alone.during({ run: works, health: { parts: [], problems: [failed] } }, 60);
  alone.during({ run: works, health: { parts: [], problems: [{ ...failed, count: 3 }] } }, 60);
  assert.deepEqual(alone.told.map(({ key }) => key), ['archive_check_failed']);
});

test('work that asks for its owner is told at once, and again when it stops once more', () => {
  const a = alarms();
  const needs = { run: { state: 'needs_you', situation: 'sign_in' }, health: fine };
  a.look(needs);
  a.during(needs, 600);
  a.during({ run: { state: 'idle' }, health: fine }, 5);
  a.during(needs, 5);
  assert.equal(a.told.length, 1);
  assert.equal(a.told[0].screen, 'collect');
  a.during({ run: works, health: fine }, 1);
  a.look(needs);
  assert.equal(a.told.length, 2);
  // The run and the server mean the same.
  const b = alarms();
  b.during({ run: { state: 'needs_you', situation: 'server_away' }, health: away('server_away') }, 90);
  assert.equal(b.told.length, 1);
});

test('what was told is still known after the app was closed', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-alarms-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const path = join(folder, 'alarms.json');
  const view = { run: { state: 'idle' }, health: { parts: [], problems: [problem('backup_overdue')] } };
  const first = alarms(path);
  first.look(view);
  assert.equal(first.told.length, 1);
  const next = alarms(path);
  // Before the server answered nobody knows whether it is over.
  next.sleep(600);
  next.look({ run: { state: 'idle' } });
  next.look({ run: { state: 'idle' }, health: away('server_away') });
  next.during(view, 60);
  assert.deepEqual(next.told, []);
});

test('the server is asked once a minute, and no answer is an answer', async () => {
  const answers = [];
  let asked = 0;
  let changes = 0;
  const health = new Health(async ({ path }) => {
    assert.equal(path, '/health');
    asked += 1;
    return answers.shift();
  }, () => changes++);
  let now = MINUTE;
  const look = async (answer, after = MINUTE) => {
    answers.splice(0, 1, answer);
    await health.look((now += after));
    return health.view;
  };
  const parts = [{ part: 'database', tone: 'ok', text: 'fine' }];
  assert.deepEqual((await look({ status: 200, body: { parts, problems: [] } })).parts, parts);
  await look({ status: 200, body: { parts: [], problems: [] } }, MINUTE / 2);
  assert.equal(asked, 1);
  assert.equal((await look({ status: 503, body: { code: 'database_unavailable' } })).trouble, 'database_away');
  assert.ok(health.view.at, 'when it was known last');
  assert.equal((await look({ status: 503, body: { code: 'service_unavailable' } })).trouble, 'server_starting');
  // What went wrong in this app says nothing about the server, and is no news for the owner.
  assert.equal((await look({ status: 0, body: { code: 'engine_silent' } })).trouble, 'engine_silent');
  assert.deepEqual([health.view.parts, causes({ run: { state: 'idle' }, health: health.view })], [[], []]);
  assert.equal((await look({ status: 0, body: null })).trouble, 'server_away');
  const before = changes;
  await look({ status: 0 });
  assert.equal(changes, before);
  assert.equal(await look({ status: 404 }), undefined);
  assert.equal(await look({ status: 200, body: 'something else' }), undefined);
  assert.equal(await look({ status: 200, body: { parts: [{ part: 1 }, ...parts], problems: [] } }).then(({ parts }) => parts.length), 1);
});

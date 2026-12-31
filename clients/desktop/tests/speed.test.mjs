// How fast and at which hours is collected, as the server holds it for all computers.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Library, changePace } from '../out/test/library.mjs';

test('only a changed timetable ends a wait early, not a rest that ends as planned', async () => {
  const windows = [{ from: 600, to: 780 }, { from: 1020, to: 1320 }];
  const at = (hours) => new Date(Date.now() + hours * 36e5).toISOString();
  const cases = [
    [{ on: true, windows }, { on: false, windows }, true], // The part of an open window was used up.
    [{ on: true, windows }, { on: true, windows, free_until: at(9) }, true],
    [{ on: true, windows }, { on: true, windows, day_free_until: at(9) }, true],
    [{ on: true, windows, day_free_until: at(-0.01) }, { on: true, windows }, false],
    [{ on: true, windows, opens_at: at(5) }, { on: true, windows: windows.slice(1), opens_at: at(3) }, true],
    [{ on: true, windows, opens_at: at(-0.01) }, { on: true, windows }, false],
    [{ on: true, windows, free_until: at(-0.01) }, { on: true, windows, opens_at: at(4) }, false],
    [undefined, { on: true, windows }, false],
  ];
  for (const [before, after, expected] of cases) {
    let hours = before;
    let looked = 0;
    const library = new Library(
      async ({ path }) => (path === '/speed' ? { status: 200, body: { speed: 'normal', offers: [{ speed: 'normal' }], used: [], hours } } : { status: 404 }),
      () => {},
      async () => void looked++,
    );
    await library.begin();
    hours = after;
    await library.begin();
    assert.equal(looked === 1, expected, JSON.stringify([before, after]));
  }
});

test('a clock that is put back does not keep it from asking', async (t) => {
  let clock = Date.now();
  t.mock.method(Date, 'now', () => clock);
  const asked = [];
  const library = new Library(async ({ path }) => (asked.push(path), { status: 0 }), () => {});
  await library.begin();
  asked.length = 0;
  clock -= 86_400_000;
  await library.look();
  assert.deepEqual(asked, ['/speed', '/photo-choice', '/captions']);
  await library.look();
  assert.equal(asked.length, 3);
});

test('a faster choice on another computer ends the wait of this one, too', async () => {
  let speed = 'normal';
  let faster = 0;
  const offers = ['slow', 'normal', 'fast'].map((name) => ({ speed: name, minutes_for_100_posts: 30, posts_a_day: 300 }));
  const library = new Library(async ({ path }) => (path === '/speed' ? { status: 200, body: { speed, offers, used: [] } } : { status: 404 }), () => {}, async () => void faster++);
  await library.begin();
  for (const [next, times] of [['normal', 0], ['fast', 1], ['slow', 1], ['normal', 2]]) {
    speed = next;
    await library.begin();
    assert.deepEqual([library.speed.speed, faster], [next, times]);
  }
});

test('a day that is counted anew ends a wait for it', async () => {
  const sent = [];
  let looked = 0;
  const state = { speed: 'fast', offers: [{ speed: 'fast' }], used: [], hours: { on: false, windows: [] }, counted: { posts: 500, lists: 3, most_posts: 500 } };
  const library = new Library(async ({ method, body }) => {
    if (method === 'PUT') {
      sent.push(body);
      state.counted = { posts: 0, lists: 0, most_posts: 500, since: '2026-01-02T03:04:05Z' };
    }
    return { status: 200, body: structuredClone(state) };
  }, () => {}, async () => void looked++);
  await library.begin();
  assert.equal(await changePace(library, { type: 'count-anew' }), undefined);
  assert.deepEqual(sent, [{ count: 'anew' }]);
  assert.equal(looked, 1);
});

test('developer mode ends a wait when it begins, and not when it goes on or ends', async () => {
  let looked = 0;
  // Its hours were set aside for longer before, so only the mode itself tells.
  const state = { speed: 'fast', offers: [{ speed: 'fast' }], used: [], hours: { on: true, windows: [], free_until: '2099-01-02T03:04:05Z', day_free_until: '2099-01-02T03:04:05Z' } };
  const library = new Library(async () => ({ status: 200, body: structuredClone(state) }), () => {}, async () => void looked++);
  await library.begin();
  for (const [developing, times] of [[{ until: '2098-01-01T02:00:00Z', posts_an_hour: 150 }, 1], [{ until: '2098-01-01T02:00:00Z', posts_an_hour: 37 }, 1], [undefined, 1], [{ until: '2098-01-01T05:00:00Z', posts_an_hour: 150 }, 2]]) {
    state.developing = developing;
    await library.begin();
    assert.equal(looked, times);
  }
});

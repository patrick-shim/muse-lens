// Collecting from what the server draws: who has the next turn, and what is never begun anew.
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { ByRota } from '../out/test/by-rota.mjs';
import { InTurn } from '../out/test/in-turn.mjs';
import { Own } from '../out/test/own.mjs';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** A server that draws, and an app whose run stands where the test puts it. */
function world({ collects = true, draws = true, own = { state: {}, change: (now) => Object.assign(own.state, now) } } = {}) {
  const all = { own, asked: [], begun: [], sets: 0, up: true, draws, collects, everything: true, now: 0, run: 0 };
  all.server = { on: true, number: 1, names: ['one', 'two', 'three'], at: 0 };
  all.next = () => {
    all.server.number++;
    all.server.at = (all.server.at + 1) % all.server.names.length;
  };
  const answer = ({ server: { on, number, names, at } } = all) => ({
    on, now: new Date(all.now).toISOString(),
    ...(names.length ? { turn: { number, profile: at, username: names[at], since: '' } } : { again_at: new Date(all.now + 20 * MINUTE).toISOString() }),
    five: names.map((username, id) => ({ id, username, had: id < at })),
  });
  all.open = () => {
    const turns = new InTurn({ own });
    all.by = new ByRota({
      own, turns,
      sets: { any: false, look: async () => void all.sets++ },
      draws: () => all.draws,
      collects: () => all.collects,
      ask: async ({ path, body }) => {
        assert.equal(path, '/rota/next');
        if (!all.up) return { status: 0 };
        all.asked.push(body.after?.became ?? '');
        if (body.after?.turn === all.server.number) all.next();
        return { status: 200, body: answer() };
      },
      idle: () => (all.works || all.waits ? undefined : { run: String(all.run), unfinished: !!all.unfinished }),
      waits: () => all.waits && { run: String(all.run), ...all.waits },
      everything: () => all.everything,
      visit: async (name) => {
        if (all.refuses) return { ok: false };
        all.begun.push(name);
        Object.assign(all, { works: true, waits: undefined, everything: false, run: all.run + 1 });
        own.change({ chosen: { names: [name], left: [name], visit: true }, missed: undefined });
        return { ok: true };
      },
      changed: () => {},
    });
  };
  all.open();
  all.after = async (long = 1000) => {
    all.now += long;
    await all.by.look(all.now);
  };
  all.ends = (missed) => {
    all.works = false;
    own.change({ chosen: { ...own.state.chosen, left: [] }, missed });
  };
  all.rests = (reason = 'pace_rest', lists = false) => Object.assign(all, { works: false, waits: { reason, lists } });
  return all;
}

test('each has one visit, and the server says who is next', async () => {
  const mac = world();
  await mac.after();
  assert.deepEqual(mac.begun, ['one']);
  await mac.after(HOUR);
  assert.deepEqual(mac.asked, [''], 'nobody asks while it works');
  mac.ends();
  mac.next();
  await mac.after();
  assert.deepEqual(mac.begun, ['one', 'two']);
});

test('the long rest brings the next one, and any other wait leaves the place', async () => {
  const mac = world();
  await mac.after();
  for (const reason of ['pace_limit', 'pace_slow_down', 'pace_rest']) {
    mac.rests(reason);
    await mac.after(11 * MINUTE);
  }
  assert.deepEqual(mac.begun, ['one'], 'the server says that its turn goes on');
  mac.next();
  await mac.after(11 * MINUTE);
  assert.deepEqual(mac.begun, ['one', 'two']);
});

test('a wait is told from another one at once, and looked at seldom after that', async () => {
  const mac = world();
  await mac.after();
  mac.rests('pace_limit');
  for (let times = 0; times < 60; times++) await mac.after(10_000);
  assert.equal(mac.asked.length, 2);
  mac.rests('pace_rest');
  await mac.after(1000);
  assert.equal(mac.asked.length, 3);
});

test('the app was closed: the same turn is not begun twice, and its work goes on', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'rota-'));
  try {
    const path = join(folder, 'own.json');
    const mac = world({ own: new Own(path) });
    await mac.after();
    const again = world({ own: new Own(path), collects: false });
    assert.deepEqual(again.own.state.chosen, { names: ['one'], left: ['one'], visit: true });
    again.rests('pace_rest');
    again.everything = false;
    await again.after();
    assert.deepEqual(again.begun, []);
    again.next();
    await again.after(11 * MINUTE);
    assert.deepEqual(again.begun, ['two']);
    // It ended, and the app was closed before it could tell why.
    again.ends([{ name: 'two', situation: 'profile_private' }]);
    const third = world({ own: new Own(path), collects: false });
    third.everything = false;
    third.server.number = 2;
    third.server.at = 1;
    await third.after();
    assert.deepEqual(third.asked, ['unavailable']);
    assert.deepEqual(third.begun, ['three']);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test('what stands for its owner is not begun anew before a day', async () => {
  const mac = world();
  await mac.after();
  Object.assign(mac, { works: false, unfinished: true });
  for (let hours = 0; hours < 23; hours++) await mac.after(HOUR);
  assert.equal(mac.begun.length, 1);
  await mac.after(2 * HOUR);
  assert.equal(mac.begun.length, 2);
});

test('work that stood and went on counts its day anew', async () => {
  const mac = world();
  await mac.after();
  Object.assign(mac, { works: false, unfinished: true });
  await mac.after();
  mac.works = true;
  await mac.after(20 * HOUR);
  mac.works = false;
  for (let hours = 0; hours < 20; hours++) await mac.after(HOUR);
  assert.equal(mac.begun.length, 1);
});

test('who paused, stopped or never collected does not ask', async () => {
  const mac = world({ collects: false });
  await mac.after();
  assert.equal(mac.asked.length, 0);
  mac.own.change({ paused: true });
  mac.collects = true;
  await mac.after();
  assert.equal(mac.asked.length, 0);
  mac.own.change({ paused: undefined });
  await mac.after();
  assert.equal(mac.asked.length, 1);
  mac.by.leaves();
  mac.ends();
  await mac.after(HOUR);
  assert.equal(mac.asked.length, 1);
  await mac.by.takesPart();
  assert.equal(mac.asked.length, 2);
});

test('the owner has their own first, also while it waits', async () => {
  const mac = world();
  mac.own.change({ rota: { on: true }, chosen: { names: ['mine'], left: ['mine'] } });
  mac.everything = false;
  mac.rests('pace_rest');
  await mac.after(HOUR);
  assert.deepEqual(mac.asked, []);
  mac.own.change({ chosen: undefined });
  await mac.after(HOUR);
  assert.deepEqual(mac.asked, [], 'one profile that they chose by itself');
  mac.waits = undefined;
  await mac.after(HOUR);
  assert.deepEqual(mac.begun, ['one']);
});

test('a run over all and the turn of a set make way', async () => {
  for (const state of [{}, { turn: { set: 1, due: '' }, chosen: { names: ['a', 'b'], left: ['a', 'b'] } }, { everybody: true }]) {
    const mac = world();
    mac.own.change(state);
    mac.rests('pace_limit');
    await mac.after();
    assert.deepEqual(mac.begun, ['one']);
    assert.equal(mac.own.state.turn, undefined);
  }
});

test('only the list waits: it is told once, and the next one begins', async () => {
  const mac = world();
  await mac.after();
  mac.rests('pace_limit', true);
  await mac.after();
  assert.deepEqual(mac.asked, ['', 'lists']);
  assert.deepEqual(mac.begun, ['one', 'two']);
});

test('the server is away, draws nothing for now, or stops drawing', async () => {
  const mac = world();
  mac.up = false;
  await mac.after();
  await mac.after(2 * MINUTE);
  assert.deepEqual(mac.begun, []);
  mac.up = true;
  mac.server.names = [];
  await mac.after(2 * MINUTE);
  await mac.after(10 * MINUTE);
  assert.equal(mac.asked.length, 1, 'it named the time');
  mac.server.names = ['one'];
  await mac.after(11 * MINUTE);
  assert.deepEqual(mac.begun, ['one']);
  mac.draws = false;
  mac.ends();
  await mac.after(HOUR);
  assert.equal(mac.asked.length, 2);
  assert.ok(mac.sets > 5, 'the sets come as before');
});

test('a visit whose end the server does not know is made once more, and then given up', async () => {
  const mac = world();
  await mac.after();
  for (let times = 0; times < 3; times++) {
    mac.ends();
    await mac.after(2 * MINUTE);
  }
  assert.deepEqual(mac.begun, ['one', 'one', 'one', 'two']);
});

test('the visit before says nothing of one that could not begin', async () => {
  const mac = world();
  await mac.after();
  mac.ends();
  mac.next();
  mac.refuses = true;
  for (let times = 0; times < 5; times++) await mac.after(2 * MINUTE);
  assert.deepEqual([...new Set(mac.asked)], [''], 'nothing is told of a profile that nobody looked at');
  mac.refuses = false;
  await mac.after(2 * MINUTE);
  assert.deepEqual(mac.begun, ['one', 'two']);
});

test('between two of them it is one collection', async () => {
  const mac = world();
  await mac.after();
  mac.ends();
  const view = { run: { state: 'done', situation: 'x' }, engine: { selected: 'one' } };
  mac.by.tells(view);
  assert.equal(view.run.state, 'working');
  assert.equal(view.engine.selected, '');
  assert.deepEqual(view.engine.drawn, { names: ['one', 'two', 'three'], left: ['one', 'two', 'three'], at: 1 });
  mac.own.change({ paused: true });
  const paused = { run: { state: 'done' }, engine: {} };
  mac.by.tells(paused);
  assert.equal(paused.run.state, 'done');
});

test('what may meet every profile does not use them up: an hour goes by, and after two tries it is given up', async () => {
  const mac = world();
  await mac.after();
  mac.ends([{ name: 'one', situation: 'posts_unread' }]);
  await mac.after();
  const view = { engine: { selected: 'one' }, run: { state: 'done' } };
  mac.by.tells(view);
  assert.deepEqual([view.run.state, view.engine.missed], ['done', [{ name: 'one', situation: 'posts_unread' }]]);
  await mac.after(50 * MINUTE);
  assert.deepEqual([mac.begun, mac.asked], [['one'], ['']]);
  await mac.after(11 * MINUTE);
  assert.deepEqual(mac.begun, ['one', 'one']);
  mac.ends([{ name: 'one', situation: 'posts_unread' }]);
  await mac.after();
  await mac.after(61 * MINUTE);
  assert.deepEqual([mac.begun, mac.asked.at(-1)], [['one', 'one', 'two'], 'unavailable']);
  mac.ends([{ name: 'two', situation: 'profile_private' }]);
  await mac.after();
  assert.equal(mac.begun.at(-1), 'three', 'a profile of its own is passed at once');
});

test('what the owner left standing holds up the others for a day, and no longer', async () => {
  const mac = world();
  await mac.after();
  mac.works = false;
  mac.own.change({ chosen: { names: ['x', 'y'], left: ['y'] } });
  await mac.after();
  await mac.after(23 * HOUR);
  assert.deepEqual(mac.begun, ['one']);
  await mac.after(2 * HOUR);
  assert.equal(mac.begun.length, 2);
});

test('whom it draws is known also when the app was opened in the middle of a visit', async () => {
  const mac = world();
  await mac.after();
  mac.open();
  mac.now += HOUR;
  await mac.after();
  await mac.after(5 * MINUTE);
  assert.deepEqual([mac.asked, mac.begun], [['', ''], ['one']]);
  const view = { engine: {}, run: { state: 'working' } };
  mac.by.tells(view);
  assert.equal(view.engine.drawn.at, 1);
});

test('whom the owner picks is left to them for ten minutes, or until something was collected', async () => {
  const mac = world();
  await mac.after();
  mac.ends();
  mac.by.picked(mac.now);
  await mac.after(9 * MINUTE);
  assert.equal(mac.begun.length, 1);
  await mac.after(2 * MINUTE);
  assert.equal(mac.begun.length, 2);
  mac.ends();
  mac.by.picked(mac.now);
  Object.assign(mac, { works: true });
  await mac.after();
  Object.assign(mac, { works: false, everything: true, waits: { reason: 'pace_rest', lists: false } });
  mac.own.change({ chosen: undefined });
  await mac.after();
  assert.equal(mac.begun.length, 3, 'all profiles were collected since, and wait');
});

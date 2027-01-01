// When the turn of the profiles comes that this computer has for itself. The dates are the server's.
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { BySchedule } from '../out/test/by-schedule.mjs';
import { Schedule } from '../out/test/schedule.mjs';
import { InTurn } from '../out/test/in-turn.mjs';
import { Own } from '../out/test/own.mjs';

const HOUR = 3_600_000;
const T = Date.parse('2026-12-29T00:00:00Z');

/** One computer with three profiles, and a server that ends the turn from what it is told. */
function world({ due = T, unfinished = false } = {}) {
  const server = { now: T, up: true, profiles: ['one', 'two', 'three'], left: ['one', 'two', 'three'], due, passed: [] };
  const answer = () => ({
    most: 5, sets: 3, anywhere: true, now: new Date(server.now).toISOString(), others: [], picked: [],
    mine: [{
      set: 1, computer: 'x', name: 'Mac', removed: false, every: 'week', late: false, due_at: new Date(server.due).toISOString(),
      due: server.now >= server.due && server.left.length > 0,
      profiles: server.profiles.map((username, id) => ({ id, username, left: server.left.includes(username) })),
    }],
  });
  const ask = async ({ method, body }) => {
    if (!server.up) return { status: 0 };
    if (method === 'POST') {
      server.passed.push(server.profiles[body.profile]);
      server.left = server.left.filter((name) => name !== server.profiles[body.profile]);
    }
    return { status: 200, body: answer() };
  };
  const own = { state: {}, change: (now) => Object.assign(own.state, now) };
  const begun = [];
  const all = { server, own, begun, idle: { unfinished } };
  const turns = new InTurn({ own });
  const schedule = new Schedule(ask, () => {});
  /** The app was closed and opened again. */
  all.open = () => {
    all.by = new BySchedule({
      schedule, own, turns, profiles: () => server.profiles.map((username, id) => ({ id, username })),
      idle: () => (all.works ? undefined : all.idle),
      collect: async (names) => {
        begun.push(names);
        all.works = true;
        own.change({ chosen: { names, left: names }, missed: undefined });
        return { ok: true };
      },
    });
  };
  all.open();
  all.at = async (hours) => {
    server.now = T + hours * HOUR;
    await all.by.look(server.now);
    await all.by.look(server.now);
  };
  all.done = (missed) => {
    all.works = false;
    own.change({ chosen: { names: own.state.chosen.names, left: [] }, missed });
  };
  return all;
}

test('it begins on the day, once, and goes on after the app broke down', async () => {
  const mac = world({ due: T + 2 * HOUR });
  await mac.at(1);
  assert.deepEqual(mac.begun, []);
  await mac.at(2);
  assert.deepEqual(mac.begun, [['one', 'two', 'three']]);
  // The profiles in turn are kept beside it, so whoever goes on with them does not begin anew.
  mac.open();
  await mac.at(3);
  mac.server.left = [];
  mac.done();
  await mac.at(4);
  await mac.at(30);
  assert.equal(mac.begun.length, 1);
  assert.deepEqual(mac.server.passed, []);
});

test('the app is closed right after the last of them: the next turn has no day of rest', async () => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-turn-'));
  try {
    const mac = world();
    await mac.at(0);
    mac.server.left = [];
    mac.done();
    // Nobody looked between the end and the close.
    writeFileSync(join(folder, 'own.json'), JSON.stringify(mac.own.state));
    mac.own.state = { ...new Own(join(folder, 'own.json')).state };
    mac.open();
    mac.server.due = T + HOUR;
    mac.server.left = [...mac.server.profiles];
    await mac.at(1);
    assert.equal(mac.begun.length, 2);
  } finally {
    rmSync(folder, { recursive: true });
  }
});

test('it was off on the day, or the server was: it begins once when both are there', async () => {
  const mac = world({ due: T - 40 * HOUR });
  mac.server.up = false;
  await mac.at(0);
  assert.equal(mac.begun.length, 0);
  mac.server.up = true;
  await mac.at(1);
  await mac.at(2);
  assert.equal(mac.begun.length, 1);
});

test('one that cannot be had is told to the server, and one that another computer has is tried again', async () => {
  const mac = world();
  await mac.at(0);
  mac.server.left = ['one', 'two'];
  mac.done([{ name: 'one', situation: 'profile_private' }, { name: 'two', situation: 'other_computer' }]);
  await mac.at(1);
  assert.deepEqual(mac.server.passed, ['one']);
  assert.equal(mac.begun.length, 1);
  await mac.at(2.1);
  assert.deepEqual(mac.begun[1], ['two']);
});

test('what another computer took is not begun, and the present one is finished', async () => {
  const mac = world();
  await mac.at(0);
  mac.server.profiles = ['two'];
  await mac.at(1);
  assert.deepEqual(mac.own.state.chosen.left, ['one', 'two']);
});

test('the owner stopped it: not again on that day', async () => {
  const mac = world();
  await mac.at(0);
  mac.works = false;
  mac.own.change({ chosen: undefined });
  await mac.at(1);
  await mac.at(24);
  assert.equal(mac.begun.length, 1);
  await mac.at(25.1);
  assert.equal(mac.begun.length, 2);
});

test('other work goes on first, and what the owner stopped has a day', async () => {
  const mac = world({ unfinished: true });
  await mac.at(1);
  assert.equal(mac.begun.length, 0);
  await mac.at(24.1);
  assert.equal(mac.begun.length, 1);
  const pc = world();
  pc.idle = undefined;
  await pc.at(48);
  assert.equal(pc.begun.length, 0);
});

test('what stands still between two of them begins anew with what is left', async () => {
  const mac = world();
  await mac.at(0);
  // The first one is done. The app was closed before the second began, and nothing takes it up.
  mac.server.left = ['two', 'three'];
  mac.own.change({ chosen: { names: ['one', 'two', 'three'], left: ['two', 'three'] } });
  mac.works = false;
  await mac.at(1);
  mac.open();
  await mac.at(1.5);
  assert.equal(mac.begun.length, 1);
  await mac.at(2.1);
  assert.deepEqual(mac.begun[1], ['two', 'three']);
  // The owner paused: that stands for a day.
  mac.works = false;
  mac.idle = { unfinished: true };
  await mac.at(3);
  await mac.at(26);
  assert.equal(mac.begun.length, 2);
  await mac.at(27.1);
  assert.equal(mac.begun.length, 3);
});

/** Two sets of one computer, and a server that knows what is left of each. */
function sets() {
  const mine = [
    { set: 1, every: 'week', due_at: '2026-12-28T15:00:00Z', due: true, late: false, profiles: [{ id: 1, username: 'one', left: true }] },
    { set: 2, every: 'month', due_at: '2026-12-27T15:00:00Z', due: true, late: false, profiles: [{ id: 2, username: 'two', left: true }] },
  ];
  const ask = async ({ method }) => {
    if (method === 'POST') throw new Error('nothing was missed');
    return { status: 200, body: { most: 10, sets: 3, now: new Date(all.now).toISOString(), others: [], picked: [], mine: structuredClone(mine) } };
  };
  const own = { state: {}, change: (now) => Object.assign(own.state, now) };
  const all = { now: T, own, mine, begun: [], works: false, ok: true };
  const by = new BySchedule({
    schedule: new Schedule(ask, () => {}), own, turns: new InTurn({ own }), profiles: () => [], idle: () => (all.works ? undefined : { unfinished: false }),
    collect: async (names) => {
      all.begun.push(names.join());
      if (!all.ok) return { ok: false };
      all.works = true;
      own.change({ chosen: { names, left: names }, missed: undefined });
      return { ok: true };
    },
  });
  all.at = async (hours) => {
    all.now = T + hours * HOUR;
    for (let look = 0; look < 3; look++) await by.look(all.now + look);
  };
  all.ends = (left) => {
    all.works = false;
    own.change({ chosen: left ? { names: own.state.chosen.names, left: [] } : undefined });
  };
  return all;
}

test('sets whose days came together go one after the other, the older one first', async () => {
  const mac = sets();
  await mac.at(0);
  await mac.at(1);
  assert.deepEqual(mac.begun, ['two']);
  // Something of it is still left, for example at another computer. The other set does not wait for that.
  mac.ends(true);
  await mac.at(1.1);
  assert.deepEqual(mac.begun, ['two', 'one']);
  mac.mine[0].due = false;
  mac.ends(true);
  await mac.at(1.5);
  assert.equal(mac.begun.length, 2);
  await mac.at(2.2);
  assert.deepEqual(mac.begun, ['two', 'one', 'two']);
});

test('after the owner stopped one set, the others that waited do not begin on that day, but a new one does', async () => {
  const mac = sets();
  await mac.at(0);
  mac.ends(false);
  await mac.at(1);
  await mac.at(20);
  assert.deepEqual(mac.begun, ['two']);
  mac.mine.push({ ...mac.mine[0], set: 3, due_at: '2026-12-29T19:00:00Z', profiles: [{ id: 3, username: 'three', left: true }] });
  await mac.at(21);
  assert.deepEqual(mac.begun, ['two', 'three']);
  // What keeps one from beginning keeps all of them.
  const pc = sets();
  pc.ok = false;
  await pc.at(0);
  await pc.at(0.5);
  assert.deepEqual(pc.begun, ['two']);
});

test('what the owner paused stays so, however many days, and the turns come again afterwards', async () => {
  const mac = world();
  await mac.at(0);
  mac.works = false;
  mac.idle = { unfinished: true };
  mac.own.change({ paused: true, chosen: { names: ['one', 'two'], left: ['two'] } });
  for (const hours of [1, 26, 200, 900]) await mac.at(hours);
  mac.open();
  await mac.at(901);
  assert.equal(mac.begun.length, 1);
  assert.deepEqual(mac.own.state.chosen.left, ['two']);
  // Nothing was going on when the owner paused.
  const pc = world();
  pc.own.change({ paused: true });
  await pc.at(48);
  assert.equal(pc.begun.length, 0);
  pc.own.change({ paused: undefined });
  await pc.at(49);
  assert.equal(pc.begun.length, 1);
});

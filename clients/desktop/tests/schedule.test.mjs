// The profiles that this computer collects from by itself, as the app reads and changes them.
import assert from 'node:assert/strict';
import test from 'node:test';
import { Schedule } from '../out/test/schedule.mjs';

const PROFILES = [{ id: 7, username: 'demo_haru' }, { id: 8, username: 'demo_jiwoo' }];
const answer = (own, rest = {}) => ({ most: 5, now: '2026-12-29T00:00:00Z', ...(own ? { own } : {}), others: [], ...rest });
const own = { computer: 'x', name: 'Mac', removed: false, every: 'week', profiles: [{ id: 7, username: 'demo_haru', left: true }], due_at: '2026-12-29T00:00:00Z', due: true, late: false };

function server(...answers) {
  const asked = [];
  const ask = async (request) => {
    asked.push(request);
    return answers.length > 1 ? answers.shift() : answers[0];
  };
  return { asked, ask };
}

test('it is read three times a minute, and a server from before this has none', async () => {
  const { asked, ask } = server({ status: 200, body: answer(own) }, { status: 0 }, { status: 404 });
  const schedule = new Schedule(ask, () => {});
  assert.equal(schedule.view, undefined);
  const now = Date.now();
  await schedule.look(now);
  await schedule.look(now + 10_000);
  assert.equal(asked.length, 1);
  assert.equal(schedule.view.own.every, 'week');
  // No answer says nothing.
  await schedule.look(now + 60_000);
  assert.equal(schedule.view.own.every, 'week');
  await schedule.look(now + 120_000);
  assert.deepEqual([schedule.view, schedule.behind], [undefined, true]);
});

test('the names are sent as numbers, and the owner hears who has the others', async () => {
  const elsewhere = [{ id: 8, username: 'demo_jiwoo', computer: 'This Windows PC' }];
  const { asked, ask } = server({ status: 200, body: answer() }, { status: 200, body: answer(own, { elsewhere }) }, { status: 200, body: answer() }, { status: 0, body: { code: 'engine_silent' } });
  const schedule = new Schedule(ask, () => {});
  const wish = { names: ['demo_haru', 'demo_jiwoo'], every: 'week' };
  assert.match((await schedule.choose(wish, PROFILES)).words, /서버가 이전 버전이거나/);
  await schedule.look();
  const { ok, words } = await schedule.choose({ ...wish, take: ['demo_haru'] }, PROFILES);
  assert.deepEqual(asked[1], { method: 'PUT', path: '/chosen', body: { profiles: [7, 8], every: 'week', take: [7] } });
  assert.equal(ok, true);
  assert.match(words, /@demo_jiwoo 프로필은 다른 PC에서 맡고 있어/);
  assert.equal('elsewhere' in schedule.view, false);
  assert.match((await schedule.choose({ names: [], every: 'week' }, PROFILES)).words, /프로필이 없습니다/);
  assert.equal((await schedule.choose(wish, PROFILES)).ok, false);
  assert.equal(schedule.view.busy, false);
  // Refused without asking the server.
  const before = asked.length;
  assert.match((await schedule.choose({ names: ['demo_nobody'], every: 'week' }, PROFILES)).words, /@demo_nobody/);
  assert.match((await schedule.choose({ names: ['a', 'b', 'c', 'd', 'e', 'f'], every: 'week' }, PROFILES)).words, /5개까지/);
  assert.equal(asked.length, before);
});

test('a name that an earlier app gave means another computer, and a real one stays', async () => {
  const others = ['This Windows PC', 'This Mac 2', 'PC-DEMO-01'].map((name, at) => ({ ...own, computer: String(at), name }));
  const schedule = new Schedule(server({ status: 200, body: answer(own, { others, picked: [{ computer: '0', name: 'This Windows PC', profiles: ['demo_haru'] }] }) }).ask, () => {});
  await schedule.look();
  assert.deepEqual(schedule.view.others.map(({ name }) => name), ['다른 PC', '다른 Mac 2', 'PC-DEMO-01']);
  assert.equal(schedule.view.picked[0].name, '다른 PC');
});

test('what is picked here is told once, again when it changes or an hour went by, and never to an earlier server', async () => {
  const { asked, ask } = server({ status: 200, body: answer() }, { status: 200, body: answer(undefined, { picked: [] }) }, { status: 0 }, { status: 200, body: answer(undefined, { picked: [] }) });
  const schedule = new Schedule(ask, () => {});
  const now = Date.now();
  const said = () => asked.filter(({ path }) => path === '/chosen/now').map(({ body }) => body.profiles);
  await schedule.look(now);
  await schedule.says(['demo_haru'], PROFILES, now);
  assert.deepEqual(said(), [], 'an earlier server');
  await schedule.look(now + 20_000);
  await schedule.says(['demo_haru'], [], now + 20_000);
  assert.deepEqual(said(), [], 'the profiles are not read yet');
  await schedule.says(['demo_jiwoo', 'demo_haru', 'gone'], PROFILES, now + 20_000);
  await schedule.says(['demo_jiwoo', 'demo_haru'], PROFILES, now + 21_000);
  assert.deepEqual(said(), [[8, 7]], 'without an answer it waits a little');
  await schedule.says(['demo_jiwoo', 'demo_haru'], PROFILES, now + 41_000);
  await schedule.says(['demo_jiwoo', 'demo_haru'], PROFILES, now + 42_000);
  await schedule.says(['demo_haru'], PROFILES, now + 43_000);
  await schedule.says(['demo_haru'], PROFILES, now + 43_000 + 3_600_000);
  await schedule.says([], PROFILES, now + 43_000 + 3_600_001);
  await schedule.says([], PROFILES, now + 43_000 + 9_000_000);
  assert.deepEqual(said().slice(1), [[8, 7], [7], [7], []]);
});

test('each set is changed alone, and an earlier server is asked for the first only', async () => {
  const mine = [{ ...own, set: 1 }, { ...own, set: 2, profiles: [] }];
  const elsewhere = [{ id: 7, username: 'demo_haru', computer: 'Mac', own: true, set: 1 }, { id: 8, username: 'demo_jiwoo', computer: 'PC' }];
  const { asked, ask } = server({ status: 200, body: answer(own) }, { status: 200, body: answer(own) }, { status: 200, body: answer(own, { sets: 3, mine, elsewhere }) });
  const schedule = new Schedule(ask, () => {});
  await schedule.look();
  assert.deepEqual([schedule.view.sets, schedule.view.mine.map(({ set }) => set)], [1, [1]]);
  const wish = { names: ['demo_haru', 'demo_jiwoo'], every: 'week' };
  assert.match((await schedule.choose({ ...wish, set: 2 }, PROFILES)).words, /이전 버전/);
  await schedule.choose({ ...wish, set: 1 }, PROFILES);
  assert.equal('set' in asked[1].body, false);
  await schedule.choose(wish, PROFILES);
  const { words } = await schedule.choose({ ...wish, set: 2 }, PROFILES);
  assert.equal(asked[3].body.set, 2);
  assert.match(words, /@demo_haru 프로필은 이 컴퓨터의 묶음 1에 있어 그대로.*@demo_jiwoo 프로필은 PC에서 지금 받고 있어 그대로/);
  assert.equal(schedule.view.mine.length, 2);
});

test('what another computer has is not begun here, and the server decides about several', async () => {
  const more = { sets: 3, mine: [{ ...own, set: 1 }], picked: [{ computer: 'b', name: 'PC', profiles: ['demo_jiwoo'], silent: false }] };
  const elsewhere = [{ id: 8, username: 'demo_jiwoo', computer: 'PC', own: false }];
  const { asked, ask } = server({ status: 200, body: answer(own, more) }, { status: 200, body: answer(own, { ...more, elsewhere }) }, { status: 200, body: answer(own, more) });
  const schedule = new Schedule(ask, () => {});
  await schedule.look();
  const never = () => false;
  const one = (name) => ({ type: 'switch-profile', name });
  const several = { type: 'collect-chosen', names: ['demo_jiwoo'] };
  assert.match(schedule.asks(one('demo_jiwoo'), PROFILES, never), /PC에서 지금 받고 있어/);
  assert.equal(schedule.asks(one('demo_jiwoo'), PROFILES, () => true), undefined, 'begun here');
  assert.equal(schedule.asks(one('demo_haru'), PROFILES, never), undefined);
  assert.equal(schedule.asks({ ...several, names: ['demo_haru'] }, PROFILES, never), undefined, 'its own set');
  assert.equal(asked.length, 1);
  assert.match(await schedule.asks(several, PROFILES, never), /@demo_jiwoo 프로필은 PC에서/);
  assert.deepEqual(asked[1].body, { profiles: [8], begin: true });
  assert.equal(await schedule.asks(several, PROFILES, never), undefined);
  // The work before it has yet to end, and what was picked is not taken back meanwhile.
  await schedule.says([], PROFILES);
  await schedule.says(['demo_jiwoo'], PROFILES);
  assert.equal(asked.length, 3);
  await schedule.says([], PROFILES);
  assert.deepEqual(asked[3].body, { profiles: [] });
});

test('a set of a computer that is gone comes here or ends, and why not is said', async () => {
  const others = [{ ...own, computer: 'old', name: 'MACBOOK-DEMO', set: 2, away: true, silent: true }];
  const before = { status: 200, body: answer(own, { others, sets: 3 }) };
  const { asked, ask } = server(before, { status: 409, body: { code: 'sets_full' } }, { status: 409, body: { code: 'computer_there' } }, { status: 404 }, { status: 200, body: answer(own, { sets: 3, mine: [own, { ...own, set: 2 }] }) });
  const schedule = new Schedule(ask, () => {});
  await schedule.look();
  const left = (rest = {}) => schedule.changes({ type: 'schedule-left', computer: 'old', set: 2, take: true, ...rest }, PROFILES);
  assert.match((await left({ set: 1 })).words, /이미 옮겼거나/);
  assert.equal(asked.length, 1);
  for (const why of [/빈 묶음이 없습니다. 묶음은 3개까지/, /방금까지 켜져/, /이전 버전/]) assert.match((await left()).words, why);
  const { ok, words } = await left();
  assert.deepEqual([ok, schedule.view.mine.length, schedule.view.busy], [true, 2, false]);
  assert.match(words, /MACBOOK-DEMO에 있던 묶음을 이 컴퓨터로/);
  assert.deepEqual(asked.at(-1), { method: 'POST', path: '/chosen/left', body: { computer: 'old', set: 2, take: true } });
});

test('a set of another computer is changed as it was seen, and never over a newer one', async () => {
  const others = [{ ...own, computer: 'pc', name: 'PC-DEMO', set: 2 }];
  const seen = { status: 200, body: answer(own, { others, sets: 3, anywhere: true }) };
  const { asked, ask } = server(seen, { status: 409, body: { code: 'set_changed' } }, seen, seen);
  const schedule = new Schedule(ask, () => {});
  await schedule.look();
  const change = { type: 'schedule', names: ['demo_jiwoo'], every: 'week', set: 2, computer: 'pc', was: { names: ['demo_haru'], every: 'two_weeks' } };
  assert.match((await schedule.changes(change, PROFILES)).words, /다른 곳에서 바뀌었습니다/);
  assert.deepEqual(asked[1].body, { profiles: [8], every: 'week', set: 2, computer: 'pc', was: { profiles: [7], every: 'two_weeks' } });
  await schedule.look();
  assert.equal(asked.length, 3, 'read again at once');
  assert.match((await schedule.changes(change, PROFILES)).words, /PC-DEMO의 묶음 2: 바꿨습니다/);
  assert.match((await schedule.changes({ ...change, computer: 'gone' }, PROFILES)).words, /다른 곳에서 바뀌었습니다/);
  assert.equal(asked.length, 4);
});

test('of a changed choice only what is new is asked about', async () => {
  const picked = [{ computer: 'b', name: 'PC', profiles: ['demo_jiwoo'], silent: false }];
  const more = { sets: 3, mine: [], picked };
  const { asked, ask } = server({ status: 200, body: answer(undefined, more) }, { status: 200, body: answer(undefined, more) });
  const schedule = new Schedule(ask, () => {});
  await schedule.look();
  const change = (names) => schedule.asks({ type: 'change-chosen', names, was: ['demo_jiwoo'] }, PROFILES, () => false);
  assert.equal(change(['demo_jiwoo']), undefined);
  assert.equal(await change(['demo_jiwoo', 'demo_haru']), undefined);
  assert.deepEqual(asked[1].body, { profiles: [7], begin: true });
});

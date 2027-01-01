// What the collect screen tells in each state, without drawing it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { collecting, offered, opening, photoWay } from '../out/test/collecting.mjs';

const now = new Date(2026, 0, 28, 12, 45).getTime();
const counts = { downloaded: 0, checked: 0, compared: 0, saved: 0, captioned: 0, noPerson: 0, kept: 0 };
const choices = [{ name: '' }, { name: 'demo_a', folder: '가' }, { name: 'demo_b', lastCheck: now }, { name: 'demo_c', stopped: true, reached: { done: 3, total: 9 } }];
const view = (run, engine = {}, photos = {}) => ({
  saved: 0,
  run: { state: 'idle', postsDone: 0, ...run },
  engine: { connection: 'connected', instagram: 'watch', selected: '', choices, ...engine, photos: { counts, flow: [], latest: [], finished: [], ...photos } },
});
const words = (lines) => lines.map(({ as, words }) => [as, words]);

test('a run says what it does, and a rest takes the place of that', () => {
  const run = { state: 'working', profile: 'demo_a', folder: '가', postsDone: 2, postsTotal: 5, step: 'person' };
  const shown = collecting(view(run), now);
  assert.equal(shown.title, 'demo_a (가)에서 새 사진을 가져오는 중');
  assert.deepEqual(words(shown.lead), [['text', '포스트 5개 중 2개를 확인했습니다.'], ['now', '사람이 있는지 확인하는 중']]);
  assert.deepEqual([shown.way, shown.canStop, shown.ribbon.running, shown.ribbon.active, shown.ribbon.ahead], [true, true, true, 'person', 3]);
  assert.deepEqual(shown.bar, { label: '확인한 포스트', value: 2, max: 5, still: false });

  const pause = { situation: 'too_many_requests', from: now - 1000, until: now + 3000 };
  const rests = collecting(view({ ...run, pause }), now);
  assert.deepEqual(rests.lead.map(({ as }) => as), ['text', 'resting', 'refused']);
  assert.deepEqual([rests.ribbon.running, rests.ribbon.active, rests.pageDoing], [false, undefined, '쉬는 중']);
  assert.deepEqual(rests.bar, { label: '쉬는 시간', value: 3000, max: 4000, still: true });
  // It is over although no news came yet.
  assert.equal(collecting(view({ ...run, pause }), now + 3000).pause, undefined);
});

test('a long rest says once how long it takes, what Instagram answered and why', () => {
  const until = now + 8 * 3_600_000;
  const refusal = { at: now - 60_000, source: 'page', said: 'Please wait' };
  const run = { state: 'waiting', situation: 'too_many_requests', until, refusal, profile: 'demo_a', postsDone: 2, postsTotal: 5 };
  const shown = collecting(view(run), now);
  assert.equal(shown.lead, '포스트 5개 중 2개를 확인했습니다.');
  assert.deepEqual([shown.rest.clock, shown.rest.at, shown.rest.tone], ['8:00:00', '20:45에 자동으로 이어집니다', 'warn']);
  assert.match(shown.rest.refused, /HTTP 429.*Please wait/);
  assert.deepEqual(shown.notices, []);
  // The time stands in the headline alone.
  for (const situation of ['too_many_requests', 'refused_elsewhere', 'pace', 'pace_day', 'pace_day_lowered', 'hours', 'rest']) {
    const { rest } = collecting(view({ ...run, situation }), now);
    assert.doesNotMatch(`${rest.title} ${rest.words}`, /\{when\}|때가 되면|20:45|undefined/, situation);
    assert.ok(rest.title, situation);
  }
  assert.equal(collecting(view(run), until + 1).rest.clock, '0:00');
  // Without a known end nothing runs down.
  assert.equal(collecting(view({ ...run, until: undefined, situation: 'server_lost' }), now).rest, undefined);
});

test('the end stays with its photos, and captions go on after it', () => {
  const run = { state: 'done', profile: 'demo_a' };
  assert.equal(collecting(view(run), now).way, false);
  const written = collecting(view(run, { selected: 'demo_a' }, { counts: { ...counts, saved: 4, captioned: 1 }, uncaptioned: 3 }), now);
  assert.deepEqual([written.way, written.title], [true, 'demo_a (가) 캡션을 쓰는 중']);
  assert.deepEqual(written.bar, { label: '쓴 캡션', value: 1, max: 4, still: true });
  assert.equal(written.ribbon.stages.at(-1).left, 3);
  assert.match(written.lead, /캡션 3장이 남았습니다/);
});

test('without a server or a login the screen has nothing but that to say', () => {
  assert.deepEqual([collecting(view({}, { connection: 'needs_code' }), now)].map(({ nothing, title, way }) => [nothing, title, way]), [[true, '새 사진 받기', false]]);
  const login = collecting(view({ state: 'needs_you', situation: 'sign_in', profile: 'demo_a' }, { instagram: 'needed' }), now);
  assert.deepEqual([login.signIn, login.way, login.page, login.title], [true, false, '직접 누르고 입력할 수 있습니다', '인스타그램에 로그인해 주세요']);
  assert.deepEqual(login.notices.map(({ key }) => key), ['why']);
  assert.match(login.notices[0].words, /위의 ‘새 사진 받기’ 버튼/);
  // The same trouble is told once.
  const lost = collecting(view({ state: 'waiting', situation: 'server_lost' }, { connection: 'problem' }), now);
  assert.deepEqual(lost.notices.map(({ key, action }) => [key, action.does.type]), [['server', 'check-connection']]);
});

test('work that waits for the owner can be stopped, as its words say, and without any there is nothing to stop', () => {
  const run = { state: 'needs_you', situation: 'profile_replaced', profile: 'demo_a' };
  assert.equal(collecting(view(run, { unfinished: { canResume: true } }), now).canStop, true);
  assert.equal(collecting(view(run), now).canStop, false);
});

test('silence is told, except during a rest', () => {
  const facts = { heard: now - 90_000, failed: 1, before: 0, later: 0, unsure: 0, skipped: { count: 2, posts: [] } };
  const run = { state: 'working', step: 'open', startedAt: now - 100_000 };
  const told = (run) => collecting(view(run, { facts }), now).facts.map(({ label }) => label);
  assert.deepEqual(told(run), ['걸린 시간', '마지막 소식', '받지 못한 사진', '건너뛴 포스트']);
  assert.deepEqual(told({ ...run, pause: { situation: 'rest', from: now, until: now + 1 } }), ['걸린 시간', '받지 못한 사진', '건너뛴 포스트']);
});

test('a photo is at one stage of its way, and that way ends where captions do', () => {
  const at = (now, photos = {}) => photoWay(now, { ...photos }).map(({ state }) => state);
  assert.deepEqual(at({ step: 'comparing' }), ['done', 'done', 'now', undefined]);
  assert.deepEqual(at({ step: 'no_person' }, { uncaptioned: 0 }), ['done', 'out', undefined, undefined, undefined]);
  assert.deepEqual(at({ step: 'sent', caption: { writing: true } }, { uncaptioned: 0 }), ['done', 'done', 'done', 'done', 'now']);
});

test('the profiles that wait for something come first', () => {
  const items = offered({ choices });
  assert.deepEqual(items.map(({ id, note }) => [id, note]).slice(0, 3), [['', '3개'], ['demo_c', '포스트 3/9까지 받음'], ['demo_a', '처음 수집']]);
  assert.deepEqual(items.map(({ section }) => section), [undefined, '받다가 멈춘 프로필 1개', '받을 프로필 1개', '받은 프로필 1개']);
  assert.deepEqual(opening({ state: 'working' }, { connection: 'connected' }, 'demo_a').map(({ state }) => state), ['done', 'now', undefined]);
});

test('a question on another site: nothing says that it can be answered where it is not', () => {
  const asks = (opens, byHand) => collecting(view({ state: 'needs_you', situation: 'check_screen', profile: 'demo_a', elsewhere: { site: 'verify.example.com', opens } }, { instagram: 'needed', byHand }), now);
  const why = ({ notices }) => notices.find(({ key }) => key === 'why')?.words;
  assert.equal(asks(true).page, '직접 열기를 누르면 여기에 나옵니다');
  assert.equal(asks(true, 'open').page, '직접 누르고 입력할 수 있습니다');
  assert.match(why(asks(true, 'open')), /아래 화면에서 마치면/);
  assert.equal(asks(false).page, '이 사이트는 앱에서 열지 않습니다');
  assert.match(why(asks(false)), /열지 않습니다/);
  const lent = asks(false, 'open');
  assert.deepEqual([lent.page, why(lent)], ['이 사이트는 앱에서 열지 않습니다', undefined]);
  assert.match(lent.lead, /웹브라우저/);
});

test('a profile that left posts for its next turn is told while the next one is collected, and in the facts of its run', () => {
  const run = { state: 'working', profile: 'demo_b', postsDone: 2, postsTotal: 5, step: 'open' };
  const chosen = { at: 1, all: 3, over: false, names: ['demo_a', 'demo_b', 'demo_c'], left: ['demo_b', 'demo_c', 'demo_a'], missed: [] };
  const lead = (more) => words(collecting(view(run, { chosen: { ...chosen, ...more } }), now).lead).map(([, said]) => said);
  assert.deepEqual(lead({ later: { name: 'demo_a', posts: 50, left: 120 } }).slice(0, 2), [
    '고른 프로필 3개 중 1번째입니다. 끝나면 다음 프로필을 받습니다.',
    'demo_a의 포스트 50개를 받았고, 남은 120개는 다음 차례에 받습니다.',
  ]);
  assert.equal(lead({}).some((said) => said.includes('다음 차례')), false);
  const facts = { failed: 0, before: 0, later: 0, unsure: 0, skipped: { count: 0, posts: [] } };
  const told = (more) => collecting(view({ state: 'done' }, { facts: { ...facts, ...more } }), now).facts.map(({ label, value }) => [label, value]);
  assert.deepEqual(told({ nextTurn: 120 }), [['다음 차례에 받을 포스트', '120개']]);
  assert.deepEqual(told({}), []);
});

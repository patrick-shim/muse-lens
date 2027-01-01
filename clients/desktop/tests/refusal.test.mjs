// What the owner sees when Instagram refused: the time, the reason and what was really received.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';
import { dayFull } from '../out/test/day-full.mjs';
import { showBegins, showElsewhere, showHours, showLists, showRefusal } from '../out/test/refusal.mjs';
import { beginNote, dayNote, elsewhereNote, goesOn, listsNote, refusalNote, speedNote } from '../out/test/presentation.mjs';

const bundled = await build({ entryPoints: [fileURLToPath(new URL('../src/host/instagram/refusal.ts', import.meta.url))], bundle: true, format: 'esm', platform: 'node', write: false });
const { RefusalWords, keptRefusal, refused, wordsOf } = await import(`data:text/javascript;base64,${Buffer.from(bundled.outputFiles[0].contents).toString('base64')}`);

const HOUR = 3_600_000;
const now = new Date(2026, 0, 28, 12, 45).getTime();
const page = { at: now - 4 * HOUR, source: 'page' };

test('a lowered day says that the refusal is the reason', () => {
  const shown = (situation, speed, refusal) => {
    const view = { run: { state: 'waiting', situation }, ...(speed ? { speed } : {}) };
    showRefusal(view, refusal, now);
    return view.run;
  };
  const lowered = { lowered: { posts_a_day: 125, refused: true } };
  assert.equal(shown('pace_day', lowered).situation, 'pace_day_lowered');
  assert.equal(shown('pace_day', lowered).refusal, undefined);
  // Only slow pages, or nothing at all: the day is simply full.
  assert.equal(shown('pace_day', { lowered: { posts_a_day: 250, refused: false } }).situation, 'pace_day');
  assert.equal(shown('pace_day', {}).situation, 'pace_day');
  // An earlier server does not tell it, this computer still knows.
  assert.equal(shown('pace_day', {}, page).situation, 'pace_day_lowered');
  assert.equal(shown('pace_day', {}, { ...page, at: now - 30 * HOUR }).situation, 'pace_day');
  assert.deepEqual(shown('too_many_requests', {}, { ...page, said: 'Please wait' }).refusal, { ...page, said: 'Please wait' });
  // Another reason is not explained by it, and an old refusal explains nothing.
  assert.equal(shown('rest', lowered, page).refusal, undefined);
  assert.equal(shown('too_many_requests', {}, { ...page, at: now - 9 * 24 * HOUR }).refusal, undefined);
});

test('while the account is refused, that is the reason on every computer', () => {
  const shown = (refusal, { situation = 'pace_day', ends = 8, state = 'waiting' } = {}) => {
    const speed = { lowered: { posts_a_day: 250, refused: true }, refused_until: new Date(now + ends * HOUR).toISOString() };
    const view = { run: { state, situation, until: now + 31 * HOUR }, speed };
    showRefusal(view, refusal, now);
    return [view.run.situation, view.run.refusal];
  };
  // The day is full for longer than the wait, but it is not why this computer rests now.
  for (const situation of ['pace', 'pace_day', 'too_many_requests']) {
    assert.deepEqual(shown(undefined, { situation }), ['refused_elsewhere', undefined]);
    // An old refusal of this computer is not this one.
    assert.deepEqual(shown({ ...page, at: now - 72 * HOUR }, { situation }), ['refused_elsewhere', undefined]);
    assert.deepEqual(shown(page, { situation }), ['too_many_requests', page]);
  }
  // It is over, and the rest of the wait is for the day.
  assert.deepEqual(shown(undefined, { ends: -1 }), ['pace_day_lowered', undefined]);
  assert.equal(shown(undefined, { situation: 'hours' })[0], 'hours');
  assert.equal(shown(undefined, { situation: 'network' })[0], 'network');
});

test('a post that is due after the open hours waits for the next ones, not for the day', () => {
  const until = now + 3.06 * HOUR;
  const shown = (posts_limit) => {
    // So it was guessed from the time left. 18 of 125 posts were opened.
    const speed = { speed: 'normal', lowered: { posts_a_day: 125, refused: true }, posts_from: new Date(until).toISOString(), posts_limit, hours: { zone: Intl.DateTimeFormat().resolvedOptions().timeZone }, used: [{ last_24_hours: { posts: 18 } }] };
    const view = { run: { state: 'waiting', situation: 'pace_day', until }, speed };
    showHours(view, { run: { waitReason: 'pace_limit' } }, now);
    showRefusal(view, undefined, now);
    return [view.run.situation, view.run.closing];
  };
  assert.deepEqual(shown('hours'), ['hours', true]);
  // An earlier server does not tell it, and also then a day with room is not the reason.
  assert.deepEqual(shown(undefined), ['pace', undefined]);
});

test('a list that waits until the next morning waits for the hours while the day has room', () => {
  const evening = Date.parse('2026-01-28T21:06:00+09:00');
  const morning = Date.parse('2026-01-29T10:59:00+09:00');
  const shown = (posts, { until = morning, more = {} } = {}) => {
    const hours = { on: true, windows: [{ from: 540, to: 1320 }], zone: 'Asia/Seoul' };
    const speed = { speed: 'normal', lowered: { posts_a_day: 125, refused: true }, hours, used: [{ last_24_hours: { posts } }], posts_from: new Date(evening + 60_000).toISOString(), ...more };
    const view = { run: { state: 'waiting', situation: 'pace_day', until }, speed };
    showHours(view, { run: { waitReason: 'pace_limit' } }, evening);
    showRefusal(view, undefined, evening);
    return [view.run.situation, view.run.closing];
  };
  assert.deepEqual(shown(40), ['hours', true]);
  // At 21:58 only the day before it was known, and the reason is the right one from the first moment on.
  assert.deepEqual(shown(47, { more: { posts_from: undefined } }), ['hours', true]);
  assert.deepEqual(shown(125, { more: { posts_from: new Date(morning).toISOString() } }), ['pace_day_lowered', undefined]);
  // It waits for other lists, and goes on this evening.
  assert.deepEqual(shown(40, { until: evening + 50 * 60_000 }), ['pace', undefined]);
  // Nothing is known of the day.
  assert.deepEqual(shown(40, { more: { used: [] } }), ['pace_day_lowered', undefined]);
});

test('of the hours of rest and a limit, the one that ends later is the reason', () => {
  const opens_at = new Date(now + 4 * HOUR).toISOString();
  const shown = (until, refusal, waitReason = 'pace_limit') => {
    const view = { run: { state: 'waiting', situation: 'pace_day', until }, speed: { hours: { opens_at } } };
    showHours(view, { run: { waitReason } }, now);
    showRefusal(view, refusal, now);
    return [view.run.situation, view.run.refusal?.at];
  };
  assert.deepEqual(shown(now + 4 * HOUR), ['hours', undefined]);
  assert.deepEqual(shown(now + 8 * HOUR), ['pace_day', undefined]);
  assert.deepEqual(shown(now + 8 * HOUR, page), ['pace_day_lowered', page.at]);
  // Also in the hours of rest it stays visible that Instagram refused.
  assert.deepEqual(shown(now + 4 * HOUR, page), ['hours', page.at]);
});

const time = (hours) => new Date(now + hours * HOUR).toISOString();
const full = { speed: 'normal', offers: [{ speed: 'normal', posts_a_day: 500 }], used: [{ last_24_hours: { posts: 125, lists: 9 } }], lowered: { posts_a_day: 125, refused: true }, posts_from: time(21) };

test('a day that is full is the reason, also when the hours of rest end before', () => {
  const speed = { ...full, hours: { opens_at: time(4) } };
  const view = { run: { state: 'waiting', situation: 'pace_day', until: now + 4 * HOUR }, speed };
  showHours(view, { run: { waitReason: 'pace_limit' } }, now);
  showLists(view, { run: { waitReason: 'pace_limit', progress: { phase: 'discovery' } } });
  showRefusal(view, page, now);
  // The refusal of this morning is told as over: nothing was refused now.
  assert.deepEqual(view.run, { state: 'waiting', situation: 'pace_day_lowered', until: now + 4 * HOUR, day: { opened: 125, most: 125 }, lists: { postsFrom: now + 21 * HOUR }, refusal: { ...page, over: true } });
  assert.equal(refusalNote(view.run.refusal, now), '인스타그램이 마지막으로 막은 때: 08:45 (HTTP 429 (Too Many Requests)). 이 앱에서 그 뒤로 막힌 적은 없습니다.');
  assert.equal(dayNote(view.run.day), '최근 24시간에 포스트 125개를 열어 하루 양 125개를 다 썼습니다.');
});

test('a full day stays the reason in its last hour', () => {
  const shown = (speed, until = 40 / 60) => {
    const view = { run: { state: 'waiting', situation: 'pace', until: now + until * HOUR }, speed };
    showHours(view, { run: { waitReason: 'pace_limit' } }, now);
    showRefusal(view, page, now);
    return [view.run.situation, view.run.refusal?.at, view.run.day];
  };
  const soon = { ...full, posts_from: time(40 / 60) };
  assert.deepEqual(shown(soon), ['pace_day_lowered', page.at, { opened: 125, most: 125 }]);
  assert.deepEqual(shown({ ...soon, lowered: undefined, used: [{ last_24_hours: { posts: 500 } }] }).slice(0, 1), ['pace_day_lowered']);
  // The day has room: it is a limit of ten minutes or an hour.
  assert.deepEqual(shown({ ...soon, used: [{ last_24_hours: { posts: 90 } }] }), ['pace', undefined, undefined]);
  // The posts could go on before, so the wait is for something else.
  assert.equal(shown({ ...soon, posts_from: time(10 / 60) })[0], 'pace');
  // The hours of rest that end with it are told as before.
  assert.equal(shown({ ...soon, hours: { opens_at: time(40 / 60) } })[0], 'hours');
});

test('a day is full only by the numbers of the one login, while the server says so', () => {
  assert.deepEqual(dayFull(full, now), { opened: 125, most: 125 });
  assert.equal(dayFull({ ...full, lowered: undefined }, now), undefined);
  assert.equal(dayFull({ ...full, used: [...full.used, ...full.used] }, now), undefined);
  assert.equal(dayFull({ ...full, posts_from: undefined }, now), undefined);
  assert.equal(dayFull(undefined, now), undefined);
  // The owner set the day aside. After a refusal that does not count.
  const normal = { ...full, lowered: undefined, used: [{ last_24_hours: { posts: 500 } }] };
  assert.deepEqual(dayFull(normal, now), { opened: 500, most: 500 });
  assert.equal(dayFull({ ...normal, hours: { day_free_until: time(5) } }, now), undefined);
  assert.deepEqual(dayFull({ ...full, hours: { day_free_until: time(5) } }, now), { opened: 125, most: 125 });
  // The count began anew, so the day has room, and the posts wait for something else.
  const anew = (posts) => ({ ...normal, counted: { posts, lists: 0, most_posts: 500, since: time(-1) } });
  assert.equal(dayFull(anew(3), now), undefined);
  assert.deepEqual(dayFull(anew(500), now), { opened: 500, most: 500 });
  assert.equal(dayFull({ ...full, developing: { until: time(2), posts_an_hour: 37 } }, now), undefined);
});

test('the night after a full day is told as the hours, and not as a day that is used up', () => {
  const opened = { ...full, lowered: undefined, used: [{ last_24_hours: { posts: 500 } }], posts_limit: 'hours', hours: { opens_at: time(9) } };
  // The last posts of the day may hold the photos back a little longer than the list.
  for (const from of [9, 9.5]) {
    const view = { run: { state: 'waiting', situation: 'pace_day', until: now + 9 * HOUR }, speed: { ...opened, posts_from: time(from) } };
    showHours(view, { run: { waitReason: 'pace_limit' } }, now);
    assert.deepEqual([view.run.situation, view.run.day], ['hours', undefined]);
    const idle = { run: { state: 'idle' }, speed: view.speed };
    showBegins(idle, 0, now);
    assert.equal(idle.run.day, undefined);
    assert.match(beginNote(idle.run, now), /^지금은 정해 둔 쉬는 시간입니다\./);
  }
});

test('before a start it is told from when the photos come', () => {
  const told = (speed, state = 'idle', rests = 0) => {
    const view = { run: { state }, speed };
    showBegins(view, rests, now);
    return beginNote(view.run, now);
  };
  const why = '최근 24시간에 포스트 125개를 열어 하루 양 125개를 다 썼습니다. 프로필을 바꿔도 같습니다.';
  assert.equal(told(full), `${why} 지금 시작하면 포스트 목록만 읽고, 사진은 내일 09:45부터 받습니다.`);
  assert.equal(told({ ...full, hours: { opens_at: time(4) } }), `${why} 지금 시작하면 포스트 목록은 16:45부터 읽고, 사진은 내일 09:45부터 받습니다.`);
  assert.equal(told({ posts_from: time(4), hours: { opens_at: time(4) } }), '지금은 정해 둔 쉬는 시간입니다. 지금 시작하면 16:45부터 받습니다.');
  assert.equal(told({ ...full, posts_from: undefined }), '');
  assert.equal(told(full, 'working'), '');
  // After a refusal not even the list is read.
  const rests = now + 8 * HOUR;
  assert.equal(told({ posts_from: time(8) }, 'idle', rests), '계정을 지키려고 앱이 잠시 쉬는 중입니다. 지금 시작하면 20:45부터 받습니다.');
  assert.equal(told(full, 'idle', rests), `${why} 지금 시작하면 포스트 목록은 20:45부터 읽고, 사진은 내일 09:45부터 받습니다.`);
});

test('a question on another site is told with the name of the site and a way through', () => {
  const shown = (elsewhere, situation = 'check_screen') => {
    const view = { run: { state: 'needs_you', situation }, engine: {} };
    showElsewhere(view, { browser: { address: '', elsewhere } });
    return view.run.elsewhere;
  };
  assert.deepEqual(shown('www.facebook.com'), { site: 'www.facebook.com', opens: true });
  assert.deepEqual(shown('verify.example.com'), { site: 'verify.example.com', opens: false });
  assert.deepEqual([shown(undefined), shown('www.facebook.com', 'network')], [undefined, undefined]);
  assert.match(elsewhereNote(shown('www.facebook.com')), /직접 열기를 누르면/);
  assert.match(elsewhereNote(shown('verify.example.com')), /열지 않습니다.*웹브라우저/);
});

test('what goes on first is told when it is only the list', () => {
  const lists = (posts_from, phase, waitReason = 'pace_limit') => {
    const view = { run: { state: 'waiting', until: now + 8 * HOUR }, speed: { posts_from } };
    showLists(view, { run: { waitReason, progress: { phase } } });
    return view.run.lists;
  };
  const from = now + 21 * HOUR;
  assert.deepEqual(lists(new Date(from).toISOString(), 'acquisition'), { postsFrom: from });
  assert.deepEqual(lists(undefined, 'discovery'), {});
  assert.equal(lists(undefined, 'acquisition'), undefined);
  assert.equal(lists(new Date(now + 8 * HOUR).toISOString(), 'acquisition'), undefined);
  assert.equal(lists(new Date(from).toISOString(), 'discovery', 'app_update'), undefined);
  assert.equal(listsNote({ postsFrom: from }, now), '이때는 포스트 목록만 이어서 읽고, 사진은 내일 09:45부터 받습니다.');
});

test('the words name only what was received', () => {
  assert.equal(goesOn('too_many_requests', now + 7 * HOUR + 58_000, now), '19:45에 자동으로 이어집니다 (인스타그램이 막아 계정 보호 중, 지금부터 7:00:58 남음)');
  assert.match(goesOn('pace_day', now + HOUR, now), /하루 양을 다 받아 앱이 쉬는 중/);
  assert.equal(refusalNote(page, now), '인스타그램에서 받은 오류: HTTP 429 (Too Many Requests) · 08:45에 받음');
  assert.equal(
    refusalNote({ ...page, said: 'Please wait', retryAfter: now }, now),
    '인스타그램에서 받은 오류: HTTP 429 (Too Many Requests) · “Please wait” · 08:45에 받음 · 인스타그램이 말한 시각 12:45',
  );
  assert(!refusalNote({ ...page, source: 'notice' }, now).includes('429'));
  const speed = { speed: 'normal', offers: [{ speed: 'normal', minutes_for_100_posts: 30, posts_a_day: 500 }], lowered: { posts_a_day: 125, refused: true } };
  assert.match(speedNote(speed), /하루 최대 500개입니다\. 지금은 인스타그램이 요청을 막아 하루 최대 125개로 줄여 받습니다/);
});

test('the words of an answer are quoted only when they are words', () => {
  assert.equal(wordsOf('{"message":"Please wait a few minutes.","status":"fail"}'), 'Please wait a few minutes.');
  assert.equal(wordsOf('Too many\r\nrequests\u202e'), 'Too many requests');
  for (const none of ['', '{}', '[]', 'null', '{"message":7}', '<html>no</html>', 'x'.repeat(301), '{"message":"<b>"}']) assert.equal(wordsOf(none), undefined);
  assert.equal(wordsOf(JSON.stringify({ message: 'x'.repeat(999) })).length, 300);
});

test('the answer and its words come in either order, and are kept', () => {
  const said = { at: now, source: 'page', said: 'Please wait' };
  assert.deepEqual(refused(said, { at: now + 40, source: 'page' }), { ...said, at: now + 40 });
  assert.deepEqual(refused({ at: now, source: 'page', retryAfterAt: now + HOUR }, said), { ...said, retryAfterAt: now + HOUR });
  assert.deepEqual(refused(said, { at: now + HOUR, source: 'page' }), { at: now + HOUR, source: 'page' });
  assert.deepEqual(keptRefusal(JSON.parse(JSON.stringify(said))), said);
  for (const wrong of [null, 7, {}, { at: 'x', source: 'page' }, { at: now, source: 'other' }, { at: -1, source: 'page' }]) assert.equal(keptRefusal(wrong), undefined);
});

test('only the answers of 429 are read, and nothing is asked of Instagram', async () => {
  const asked = [];
  const words = [];
  const reader = new RefusalWords({ sendCommand: async (method, { requestId }) => (asked.push([method, requestId]), { body: '{"message":"Please wait"}' }) }, (text) => words.push(text));
  const answer = (requestId, status, url, type = 'XHR', more = {}) => {
    reader.heard('Network.responseReceived', { requestId, type, response: { status, url, ...more } });
    reader.heard('Network.loadingFinished', { requestId });
  };
  const site = 'https://www.instagram.com';
  answer('1', 429, `${site}/api/v1/feed/`);
  answer('2', 200, `${site}/api/v1/feed/`);
  answer('3', 429, `${site}/logging/`);
  answer('4', 429, 'https://example.com/api/');
  answer('5', 429, `${site}/demo_haru/`, 'Document');
  answer('6', 429, `${site}/api/v1/feed/`, 'Fetch', { fromDiskCache: true });
  reader.heard('Page.frameNavigated', null);
  await new Promise((done) => setTimeout(done, 5));
  assert.deepEqual(asked, [['Network.getResponseBody', '1'], ['Network.getResponseBody', '5']]);
  assert.deepEqual(words, ['Please wait', 'Please wait']);
});

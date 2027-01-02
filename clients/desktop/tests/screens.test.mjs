// The real screens in a browser: every one with the keyboard alone, and the way of a new owner.
// What the tests expect to read is in the time of Korea.
process.env.TZ = 'Asia/Seoul';
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { keyboardTroubles } from '../../../ui/tests/keyboard.mjs';
import { all, screenOf } from './fixtures/screen.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, view, options) {
  const page = await screenOf(browser, { view, width: 1280, height: 860, ...options });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await page.close();
    assert.deepEqual(errors, []);
  });
  return page;
}
const menu = (page, name) => page.locator('.sui-appbar nav').getByRole('button', { name: new RegExp(`^${name}`) });
const sent = (page) => page.evaluate(() => window.sent.splice(0));
const focused = (page) => page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent);

const DROPPED = [{ src: 'data:,', score: 0.2, profile: 'demo_haru', post: 'p1', slide: 1, at: Date.now(), asked: false }];
const plan = (computer, name, usernames, more = {}) => ({ computer, set: 1, name, removed: false, every: 'two_weeks', profiles: usernames.map((username, i) => ({ id: i + 1, username, left: false })), due_at: '2027-01-11T15:00:00Z', due: false, late: false, ...more });
const planned = (own, others = []) => ({ ...all.idle, schedule: { most: 10, sets: 3, anywhere: true, now: '2026-12-29T00:00:00Z', busy: false, mine: own ? [own].flat() : [], others, picked: [] } });
all.scheduled = planned(plan('a', '거실 Mac', ['demo_haru']), [plan('b', '작업실 PC', ['demo_minseo'])]);
all.newer = { ...all.idle, serverCan: ['name_computer', 'leave_server'] };
/** In the settings. The status at the top has the word too, and only leads there. */
const SERVER = /^서버\s*연결됨/;
/** A state, the screen, and what is pressed there. */
const PLACES = [
  ['library'], ['login'], ['paused'], ['refused'], ['problem'], ['idle'], ['unconnected'], ['unread'],
  ['working', '캡션'], ['working', '프로필'], ['health', '상태'], ['working', '기록'], ['working', '설정'], ['unconnected', '설정'],
  ['idle', '설정', '시간 바꾸기'], ['idle', '설정', '버전과 업데이트'], ['idle', '설정', SERVER], ['newer', '설정', SERVER], ['idle', '설정', '인스타그램'],
  ['idle', '설정', '받지 않은 사진 보기'], ['idle', '설정', '기준 자세히 정하기'], ['idle', '프로필', '프로필 추가'], ['idle', '프로필', '여러 개 골라 받기'], ['scheduled', '프로필'], ['scheduled', '프로필', '바꾸기'], ['computers'],
];
for (const [state, screen, press] of PLACES)
  test(`the keyboard reaches everything: ${[state, screen, press].filter(Boolean).join(', ')}`, async (t) => {
    const page = await open(t, all[state], { dropped: DROPPED });
    if (screen) await menu(page, screen).click();
    if (press) await page.getByRole('button', { name: press }).first().click();
    await page.waitForTimeout(400);
    assert.deepEqual(await keyboardTroubles(page), []);
  });

test('the gallery is in the menu, and the screen of the app stays as it is', async (t) => {
  const page = await open(t, all.idle);
  const gallery = { type: 'server-screen', screen: 'gallery' };
  await menu(page, '상태').click();
  await sent(page);
  await menu(page, '갤러리').click();
  assert.deepEqual(await sent(page), [gallery]);
  await page.keyboard.press('Control+7');
  assert.deepEqual(await sent(page), [gallery]);
  assert.equal(await menu(page, '상태').getAttribute('aria-current'), 'page');
  // The others keep the keys that they had.
  await page.keyboard.press('Control+6');
  assert.equal(await menu(page, '설정').getAttribute('aria-current'), 'page');
});

test('this computer gets another name, and leaves the server only after a second question', async (t) => {
  const page = await open(t, all.newer);
  await menu(page, '설정').click();
  await page.getByRole('button', { name: SERVER }).click();
  const name = page.getByLabel('이 컴퓨터 이름');
  const change = page.getByRole('button', { name: '이름 바꾸기' });
  assert.equal(await change.isDisabled(), true);
  await name.fill(' 부엌 Mac ');
  await change.click();
  assert.deepEqual(await sent(page), [{ type: 'computer-name', name: '부엌 Mac' }]);
  await page.getByRole('button', { name: '연결 끊기' }).click();
  const question = page.getByRole('dialog', { name: '이 컴퓨터의 연결을 끊을까요?' });
  await question.waitFor();
  assert.deepEqual(await sent(page), []);
  await question.getByRole('button', { name: '연결 끊기' }).click();
  assert.deepEqual(await sent(page), [{ type: 'disconnect' }]);
});

test('a new owner is led from the first screen to the first photo, without a pointer', async (t) => {
  const page = await open(t, all.unconnected, { answers: { GET: { status: 200, body: { total: 0, next_cursor: null, profiles: [] } } } });
  const keys = (text) => page.keyboard.type(text);
  await page.getByRole('button', { name: '연결하기' }).focus();
  await page.keyboard.press('Enter');
  // The address is typed at once.
  await page.getByLabel('서버 주소').waitFor();
  assert.equal(await page.getByLabel('서버 주소').evaluate((field) => field === document.activeElement), true);
  await keys('nas.home:8081');
  await page.keyboard.press('Tab');
  await keys('거실 Mac');
  await page.keyboard.press('Enter');
  assert.deepEqual(await sent(page), [{ type: 'enroll', code: 'nas.home:8081', computer: '거실 Mac' }]);

  const show = (view) => page.evaluate((next) => window.show(next), view);
  await show(all.connecting);
  await page.getByText('042 917').waitFor();
  // Accepted: what comes next is said without looking for it.
  await show({ ...all.unconnected, engine: { ...all.unconnected.engine, connection: 'connected', joining: { ...all.unconnected.engine.joining, needed: false } } });
  const next = page.locator('[aria-current="step"]');
  await next.getByText('받을 프로필 추가하기').waitFor();
  await next.getByRole('button', { name: '프로필 추가' }).focus();
  await page.keyboard.press('Enter');
  // The form is open, and its first field waits for the name.
  await page.getByRole('dialog').getByLabel('인스타그램 이름').waitFor();
  await keys('demo_haru');
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => window.sent.length > 0);
  const [added] = await sent(page);
  assert.equal(added.method, 'POST');
  assert.equal(added.body.username, 'demo_haru');
});

test('the computers stand above the collection, and without news of others the screen is as before', async (t) => {
  const page = await open(t, all.computers);
  const row = page.getByRole('list', { name: '컴퓨터마다 하는 일' });
  assert.deepEqual(await row.getByRole('listitem').allInnerTexts().then((all) => all.map((text) => text.replace(/\s+/g, ' '))), [
    'MacBook 이 컴퓨터 받는 중 하루 151 / 212개', '랩톱 받는 중 소라 283 / 1,112개', '작업실 PC 받는 중 지우 3 / 350개',
  ]);
  await page.getByRole('button', { name: '작업실 PC: 일시정지' }).click();
  assert.equal(await row.getByRole('button').count(), 1, 'only of the one that takes it');
  assert.deepEqual(await sent(page), [{ type: 'order-computer', computer: 'b', order: 'pause' }]);
  // It is told once what is received now.
  assert.equal(await page.locator('.strip-now').count(), 0);
  // Alone, or with a server from before this.
  for (const computers of [all.computers.computers.slice(0, 1), undefined]) {
    await page.evaluate((next) => window.show(next), { ...all.computers, computers });
    await row.waitFor({ state: 'detached' });
    assert.equal(await page.locator('.strip-now').count(), 1);
  }
});

test('settings stay open when nothing was connected there', async (t) => {
  const page = await open(t, all.idle);
  await menu(page, '설정').click();
  await page.evaluate((next) => window.show(next), all.done);
  await page.getByRole('heading', { name: '설정', exact: true }).waitFor();
  // The menu opens the list of profiles, and no form.
  await menu(page, '프로필').click();
  await page.getByRole('heading', { name: /^프로필/ }).first().waitFor();
  assert.equal(await page.getByRole('dialog').count(), 0);
});

test('another language counts at once, on the screen that is open', async (t) => {
  const page = await open(t, all.done);
  await menu(page, '설정').click();
  await page.getByRole('radio', { name: 'English' }).click();
  assert.deepEqual(await sent(page), [{ type: 'language', language: 'en' }]);
  const inEnglish = { ...all.done, settings: { ...all.done.settings, language: 'en' } };
  await page.evaluate((next) => window.show(next), inEnglish);
  await page.getByRole('heading', { name: 'Settings', exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.lang), 'en');
  for (const [entry, title] of [['Status', 'Status'], ['History', 'History'], ['Captions', /captions/], ['Profiles', /profiles$/i]]) {
    await menu(page, entry).click();
    await page.getByRole('heading', { name: title }).first().waitFor();
  }
  await page.evaluate((next) => window.show(next), all.done);
  await page.getByRole('heading', { name: /^프로필/ }).first().waitFor();
});

test('a question about another profile takes the focus and gives it back', async (t) => {
  const page = await open(t, all.many);
  const jiwoo = page.locator('.strip').getByRole('button', { name: /지우/ });
  await jiwoo.focus();
  await page.keyboard.press('Enter');
  await page.getByText('이제 지우 프로필을 받을까요?').waitFor();
  assert.equal(await focused(page), '그대로 두기');
  await page.keyboard.press('Escape');
  await jiwoo.waitFor();
  assert.match(await focused(page), /지우/);
  assert.deepEqual(await sent(page), []);

  await page.getByRole('button', { name: '프로필 찾기' }).focus();
  await page.keyboard.press('Enter');
  await page.keyboard.type('없는 이름');
  await page.getByText('찾는 이름이 없습니다').first().waitFor();
  await page.keyboard.press('Escape');
  assert.equal(await focused(page), '프로필 찾기');
});

test('a screen that is opened while nobody sees the window is there at once, and what was there does not come again', async (t) => {
  const page = await open(t, all.idle);
  const seen = (yes) => page.evaluate((now) => document.documentElement.toggleAttribute('data-unseen', !now), yes);
  const clear = () => page.locator('main').evaluate((main) => getComputedStyle(main).opacity);
  const ended = () => page.waitForFunction(() => getComputedStyle(document.querySelector('main')).opacity === '1');
  await ended();
  await seen(false);
  assert.equal(await clear(), '1');
  await seen(true);
  assert.equal(await clear(), '1');

  await menu(page, '설정').click();
  await seen(false);
  await menu(page, '수집').click();
  await page.waitForTimeout(100);
  assert.equal(await clear(), '1');
  await seen(true);
  await ended();
});

test('several profiles are chosen and collected from in that order, after a question while work goes on', async (t) => {
  const page = await open(t, all.working);
  await menu(page, '프로필').click();
  await page.getByRole('button', { name: '여러 개 골라 받기' }).click();
  const go = page.getByRole('button', { name: '고른 프로필만 받기' });
  assert.equal(await go.isDisabled(), true);
  const rows = page.locator('.manage-list').getByRole('checkbox');
  const names = [];
  for (const at of [2, 0]) {
    await rows.nth(at).focus();
    await page.keyboard.press('Space');
    assert.equal(await rows.nth(at).getAttribute('aria-checked'), 'true');
    names.push(await rows.nth(at).locator('b').textContent());
  }
  await page.getByText('2/10개를 골랐습니다').waitFor();
  await go.click();
  await page.getByText('이제 고른 프로필 2개를 받을까요?').waitFor();
  await sent(page);
  await page.getByRole('button', { name: '바꾸기' }).click();
  const [command] = (await sent(page)).filter(({ type }) => type === 'collect-chosen');
  assert.equal(command.switch, true);
  assert.equal(command.names.length, 2);
  command.names.forEach((name, at) => assert.ok(names[at].includes(name), `${name} is not ${names[at]}`));
});

test('a set is made from the card, and one of another set only moves when the owner says so', async (t) => {
  const page = await open(t, planned(undefined));
  await menu(page, '프로필').click();
  const names = await page.evaluate(() => window.muselens.view().then(({ engine }) => engine.choices.filter(({ name }) => name).map(({ name }) => name)));
  await page.evaluate((next) => window.show(next), planned(plan('a', '거실 Mac', [names[2]]), [plan('b', '작업실 PC', [names[1]], { set: 2 })]));
  await page.getByRole('button', { name: '묶음 하나 더 만들기' }).click();
  const box = (name) => page.locator('.manage-list').getByRole('checkbox').filter({ hasText: name });
  await box(names[0]).click();
  await page.getByText('작업실 PC, 묶음 2에 있어 고를 수 없습니다').waitFor();
  await page.getByText('묶음 1에 있어 고를 수 없습니다', { exact: true }).waitFor();
  assert.deepEqual([await box(names[1]).isDisabled(), await box(names[2]).isDisabled(), await box(names[3]).isDisabled()], [true, true, false]);
  await page.getByRole('button', { name: `${names[1]} 이 묶음으로 옮기기` }).click();
  await page.getByText('묶음 2: 2/10개를 골랐습니다').waitFor();
  await page.getByText('한 달마다', { exact: true }).click();
  await page.getByRole('button', { name: '묶음 저장' }).click();
  assert.deepEqual((await sent(page)).filter(({ type }) => type === 'schedule'), [{ type: 'schedule', names: names.slice(0, 2), every: 'month', set: 2, take: [names[1]], was: { names: [], every: 'two_weeks' } }]);
  // To be received now: what is in a set of this computer can be chosen, and what another one has cannot be moved.
  await page.getByRole('button', { name: '여러 개 골라 받기' }).click();
  assert.deepEqual([await box(names[1]).isDisabled(), await box(names[2]).isDisabled()], [true, false]);
  assert.equal(await page.getByRole('button', { name: '이 묶음으로 옮기기' }).count(), 0);
  await page.getByRole('button', { name: '그만두기' }).click();
  assert.equal(await page.getByRole('button', { name: new RegExp(`${names[1]}.*(지금|이어서) 받기`) }).isDisabled(), true);
});

test('each set of this computer shows its next day, is changed from what it has and can end', async (t) => {
  const page = await open(t, planned([plan('a', '거실 Mac', ['demo_a']), plan('a', '거실 Mac', ['demo_c'], { set: 2, every: 'week' }), plan('a', '거실 Mac', ['demo_d'], { set: 3 })], [plan('b', '작업실 PC', ['demo_b'], { due: true, profiles: [{ id: 9, username: 'demo_b', left: true }] })]));
  await menu(page, '프로필').click();
  await page.getByText('1주마다, 다음은 1월 12일').waitFor();
  await page.getByText('1월 12일부터 받을 차례, 1개 남음').waitFor();
  await page.getByText('한 컴퓨터에 묶음은 3개까지입니다').waitFor();
  await page.getByRole('button', { name: '바꾸기' }).nth(1).click();
  await page.getByText('묶음 2: 1/10개를 골랐습니다').waitFor();
  await page.getByRole('button', { name: '그만두기' }).click();
  await page.getByRole('button', { name: '그만 받기' }).nth(1).click();
  await page.getByRole('dialog').getByRole('button', { name: '그만 받기' }).click();
  assert.deepEqual((await sent(page)).filter(({ type }) => type === 'schedule'), [{ type: 'schedule', names: [], every: 'week', set: 2, was: { names: ['demo_c'], every: 'week' } }]);
});

test('the sets of a computer that is away can be brought here or end, after a question', async (t) => {
  const away = { due: false, away: true, silent: true, last_seen: '2026-12-20T00:00:00Z' };
  const page = await open(t, planned(undefined, [plan('b', '작업실 PC', ['demo_haru'], away), plan('c', '서재 PC', ['demo_yuna'], { ...away, removed: true, set: 2 }), plan('d', '거실 PC', ['demo_jiwoo'])]));
  await menu(page, '프로필').click();
  await page.getByText('12월 20일부터 소식 없음').waitFor();
  await page.getByText('연결을 끊은 컴퓨터').waitFor();
  assert.equal(await page.getByRole('button', { name: '이 Mac으로 가져오기' }).count(), 2);
  await page.getByRole('button', { name: '이 Mac으로 가져오기' }).first().click();
  await page.getByRole('button', { name: '지우기' }).nth(1).click();
  await page.getByText('서재 PC의 묶음 2, 지울까요?').waitFor();
  await page.getByRole('dialog').getByRole('button', { name: '지우기' }).click();
  assert.deepEqual((await sent(page)).filter(({ type }) => type === 'schedule-left'), [
    { type: 'schedule-left', computer: 'b', set: 1, take: true },
    { type: 'schedule-left', computer: 'c', set: 2, take: false },
  ]);
});

test('who has which profile shows on the list, before and while others are chosen', async (t) => {
  const view = planned(plan('a', '거실 Mac', ['demo_haru']), [plan('b', '작업실 PC', ['demo_minseo'])]);
  view.schedule.picked = [{ computer: 'b', name: '작업실 PC', profiles: ['demo_minseo', 'demo_jiwoo'] }, { computer: 'c', name: '서재 PC', profiles: ['demo_yuna'] }];
  const page = await open(t, view);
  await menu(page, '프로필').click();
  const row = (name) => page.locator('.manage-list li').filter({ hasText: name });
  const look = async () => {
    await row('demo_haru').getByText('이 Mac, 묶음 1').waitFor();
    await row('demo_jiwoo').getByText('작업실 PC, 지금 받기', { exact: true }).waitFor();
    await row('demo_yuna').getByText('서재 PC, 지금 받기', { exact: true }).waitFor();
    assert.deepEqual(await row('demo_minseo').locator('.sui-tag').allTextContents(), ['작업실 PC, 묶음 1'], 'one computer is told once');
  };
  await look();
  assert.deepEqual(await page.locator('.shares h3').allTextContents(), ['이 Mac', '작업실 PC', '서재 PC'], 'each computer once, this one first');
  assert.equal(await page.getByRole('list', { name: '작업실 PC, 지금 받기' }).getByRole('listitem').count(), 1);
  await page.getByRole('button', { name: '여러 개 골라 받기' }).click();
  await look();
});

test('a profile that two computers have is marked with both, and what became of each is said', async (t) => {
  const view = planned(undefined, [plan('b', '다른 PC', ['demo_haru', 'demo_yuna'], { due: true, due_at: '2026-12-28T15:00:00Z', profiles: ['demo_haru', 'demo_yuna'].map((username, id) => ({ id, username, left: true })) })]);
  view.engine = { ...view.engine, chosen: { at: 2, all: 3, over: false, names: ['demo_minseo', 'demo_jiwoo', 'demo_haru'], left: ['demo_jiwoo', 'demo_haru'], missed: [] } };
  view.run = { ...all.working.run, state: 'working', profile: 'demo_jiwoo' };
  const page = await open(t, view);
  await menu(page, '프로필').click();
  await page.getByText('오늘 받을 차례, 2개 남음').waitFor();
  const chip = (list, name) => page.getByRole('list', { name: list }).getByRole('listitem').filter({ hasText: name });
  await chip('이 Mac, 지금 받기', 'demo_minseo').getByText('끝남').waitFor();
  await chip('이 Mac, 지금 받기', 'demo_jiwoo').getByText('받는 중').waitFor();
  await chip('이 Mac, 지금 받기', 'demo_haru').getByText('다른 PC도 고름').waitFor();
  await chip('다른 PC, 묶음 1', 'demo_haru').getByText('이 Mac도 고름').waitFor();
  assert.equal(await chip('다른 PC, 묶음 1', 'demo_yuna').getByText('도 고름').count(), 0);
  const tags = await page.locator('.manage-list li').filter({ hasText: 'demo_haru' }).locator('.sui-tag').allTextContents();
  assert.deepEqual(tags.slice(0, 3), ['2대가 겹쳐 고름', '이 Mac, 지금 받기', '다른 PC, 묶음 1']);
});

test('everything on the card is changed right there: what is received now, and the sets of every computer', async (t) => {
  const view = planned(plan('a', '거실 Mac', ['demo_yuna', 'demo_seoa']), [plan('b', '다른 PC', ['demo_haru', 'demo_minseo'])]);
  const was = ['demo_jiwoo', 'demo_haru'];
  view.engine = { ...view.engine, chosen: { at: 1, all: 2, over: false, names: was, left: was, missed: [] } };
  view.run = { ...all.working.run, state: 'working', profile: 'demo_jiwoo' };
  const page = await open(t, view);
  await menu(page, '프로필').click();
  const chip = (list, name) => page.getByRole('list', { name: list }).getByRole('listitem').filter({ hasText: name });
  await chip('이 Mac, 지금 받기', 'demo_jiwoo').getByRole('button', { name: /빼기/ }).click();
  await chip('이 Mac, 묶음 1', 'demo_yuna').getByRole('button', { name: /빼기/ }).click();
  await chip('다른 PC, 묶음 1', 'demo_minseo').getByRole('button', { name: /빼기/ }).click();
  const two = { names: ['demo_haru', 'demo_minseo'], every: 'two_weeks' };
  assert.deepEqual(await sent(page), [
    { type: 'change-chosen', names: ['demo_haru'], was },
    { type: 'schedule', names: ['demo_seoa'], every: 'two_weeks', set: 1, was: { names: ['demo_yuna', 'demo_seoa'], every: 'two_weeks' } },
    { type: 'schedule', names: ['demo_haru'], every: 'two_weeks', set: 1, computer: 'b', was: two },
  ]);
  // One that two of them have leaves the side that the owner says.
  await chip('이 Mac, 지금 받기', 'demo_haru').getByRole('button', { name: '다른 PC도 고름' }).click();
  await page.getByRole('dialog').getByRole('button', { name: '이 Mac, 지금 받기에서 빼기' }).waitFor();
  await page.getByRole('dialog').getByRole('button', { name: '다른 PC, 묶음 1에서 빼기' }).click();
  assert.deepEqual(await sent(page), [{ type: 'schedule', names: ['demo_minseo'], every: 'two_weeks', set: 1, computer: 'b', was: two }]);
  // The order, and all at once.
  await page.locator('.share').filter({ hasText: '지금 받기' }).getByRole('button', { name: '바꾸기' }).click();
  await page.getByText('지금 받기: 2/10개를 골랐습니다').waitFor();
  await page.getByRole('list', { name: '받는 순서' }).getByRole('button', { name: /앞으로/ }).click();
  await page.getByRole('button', { name: '이대로 받기' }).click();
  assert.deepEqual(await sent(page), [{ type: 'change-chosen', names: ['demo_haru', 'demo_jiwoo'], was }]);
  await page.locator('section[aria-label="다른 PC"]').getByRole('button', { name: '바꾸기' }).click();
  await page.getByText('다른 PC의 묶음 1: 2/10개를 골랐습니다').waitFor();
  await page.getByRole('button', { name: '그만두기' }).click();
  await page.locator('section[aria-label="다른 PC"]').getByRole('button', { name: '지우기' }).click();
  await page.getByRole('dialog').getByRole('button', { name: '지우기' }).click();
  assert.deepEqual(await sent(page), [{ type: 'schedule', names: [], every: 'two_weeks', set: 1, computer: 'b', was: two }]);
});

test('the strip shows only those that were chosen, also during a rest, and all of them when asked', async (t) => {
  const chosen = { at: 2, all: 3, over: false, names: ['demo_yuna', 'demo_haru', 'demo_jiwoo'], left: ['demo_haru', 'demo_jiwoo'], missed: ['demo_yuna'] };
  const view = { ...all.working, engine: { ...all.working.engine, chosen }, run: { ...all.working.run, profile: 'demo_haru' } };
  const page = await open(t, view);
  const row = (name) => page.locator('.strip').getByRole('list', { name }).getByRole('listitem');
  await page.locator('.strip').getByText('선택 수집 2/3').waitFor();
  assert.deepEqual([await row('받은 프로필').count(), await row('받을 프로필').count()], [1, 1]);
  assert.match(await row('받은 프로필').innerText(), /유나[\s\S]*건너뜀/);
  await page.evaluate((next) => window.show(next), { ...view, run: { ...view.run, state: 'waiting' } });
  assert.equal(await row('받을 프로필').count(), 1);
  await page.getByRole('button', { name: '모든 프로필 보기' }).click();
  assert.ok((await row('받은 프로필').count()) + (await row('받을 프로필').count()) > 2);
  await page.getByRole('button', { name: '고른 프로필만 보기' }).click();
  // The owner took up all of them.
  const { chosen: _, ...engine } = view.engine;
  await page.evaluate((next) => window.show(next), { ...view, engine: { ...engine, selected: '' } });
  await page.locator('.strip').getByText('전체 수집').waitFor();
  assert.ok((await row('받은 프로필').count()) + (await row('받을 프로필').count()) > 2);
});

test('no more than ten profiles can be chosen, and one that is taken back makes room', async (t) => {
  const profiles = Array.from({ length: 12 }, (_, i) => ({ id: i + 1, username: `demo_${i}`, folder: null, state: 'on', priority: 'normal', photos: 1, version: 1, work: null, last_check: null }));
  const page = await open(t, all.idle, { answers: { GET: { status: 200, body: { total: 12, next_cursor: null, profiles } } } });
  await menu(page, '프로필').click();
  await page.getByRole('button', { name: '여러 개 골라 받기' }).click();
  const rows = page.locator('.manage-list').getByRole('checkbox');
  for (let at = 0; at < 10; at++) await rows.nth(at).click();
  await page.getByText('10/10개를 골랐습니다. 여기까지').waitFor();
  assert.deepEqual([await rows.nth(10).isDisabled(), await rows.nth(0).isDisabled()], [true, false]);
  await rows.nth(0).click();
  assert.equal(await rows.nth(10).isDisabled(), false);
});

// The owner saw the whole screen jump up and down with every line that came and went at its top.
test('nothing moves while the words at the top of the collection change', async (t) => {
  const view = all.working;
  const { run, engine } = view;
  const next = Date.now() + 3e5;
  const pause = (situation) => ({ ...view, run: { ...run, pause: { situation, from: next - 6e5, until: next } } });
  const names = ['demo_jiwoo', 'demo_sora', 'demo_haru'];
  const states = {
    next: { ...view, run: { ...run, next } },
    list: { ...view, run: { ...run, step: 'find', postsTotal: undefined, found: 240, next } },
    pause: pause('pace'),
    turn: { ...view, run: { ...run, pause: { situation: 'pace', turn: true, from: next - 6e5, until: next } } },
    refused: pause('too_many_requests'),
    silent: { ...view, engine: { ...engine, facts: { ...engine.facts, heard: next - 6e5 } } },
    chosen: { ...view, run: { ...run, next }, engine: { ...engine, chosen: { at: 1, all: 3, over: false, names, left: names, missed: [] } } },
    all: { ...view, engine: { ...engine, inTurn: 2 } },
    stop: { ...view, run: { ...run, step: 'stop' } },
  };
  const news = { ...view, engine: { ...engine, forgetful: true } };
  const page = await open(t, view);
  for (const [width, height] of [[1728, 1080], [1440, 860], [1280, 800], [1103, 738], [720, 600]]) {
    await page.setViewportSize({ width, height });
    const places = async (shown, ...parts) => {
      await page.evaluate((next) => window.show(next), shown);
      await page.waitForTimeout(60);
      return page.evaluate((parts) => parts.map((part) => [part, document.querySelector(part).getBoundingClientRect().top]), parts);
    };
    const above = ['.collect > .sui-progress', '.sui-flow'];
    const everything = [...above, '.below', '.strip'];
    const before = await places(view, ...everything);
    for (const [name, state] of Object.entries(states)) assert.deepEqual(await places(state, ...everything), before, `${name} at ${width}`);
    // News takes its room below the ribbon.
    assert.deepEqual(await places(news, ...above), before.slice(0, above.length), `news at ${width}`);
    assert.equal(await page.locator('.way ~ .sui-notice').count(), 1);
  }
});

// The owner took the grey ribbon of a rest for a new, darker color.
test('the ribbon keeps its colors in a rest, and is grey only once the work has stopped', async (t) => {
  const dims = async (name) => {
    const view = structuredClone(all[name]);
    // A caption that is being written would keep it colored by itself.
    delete view.engine.photos.now;
    const page = await open(t, view, { width: 1728, height: 1080 });
    return page.locator('.sui-ribbon-band').evaluate((band) => getComputedStyle(band).filter !== 'none');
  };
  for (const name of ['working', 'resting', 'waiting']) assert.equal(await dims(name), false, name);
  for (const name of ['paused', 'problem']) assert.equal(await dims(name), true, name);
});

// The owner saw the photos stop and start again with every piece of news.
test('a photo comes out of the page and floats through the stages without a halt', async (t) => {
  const view = structuredClone(all.working);
  view.engine.photos.flow = [];
  const page = await open(t, view, { width: 1728, height: 1080 });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  const slot = await page.locator('.browser-slot').boundingBox();
  const { places, wait } = await page.evaluate(async (base) => {
    const src = document.querySelector('.finished img').src;
    const tell = (photo) => window.show({ ...base, engine: { ...base.engine, photos: { ...base.engine.photos, flow: photo ? [{ id: 'one', src, ...photo }] : [] } } });
    const places = [];
    let watching = true;
    const look = () => {
      const card = document.querySelector('[data-photo="one"]');
      const box = card?.getBoundingClientRect();
      if (box) places.push([performance.now(), box.x + box.width / 2, box.y + box.height / 2]);
      if (watching) requestAnimationFrame(look);
    };
    look();
    const sleep = (time) => new Promise((done) => setTimeout(done, time));
    for (const [photo, time] of [[{ stage: 'download', src: undefined }, 200], [{ stage: 'person' }, 700], [{ stage: 'compare' }, 900], [{ stage: 'compare', dropped: true }, 300]]) {
      tell(photo);
      await sleep(time);
    }
    const wait = document.querySelector('[data-photo="one"]').style.getPropertyValue('--wait');
    watching = false;
    // Taken away, it leaves nothing behind.
    tell();
    await sleep(500);
    return { places, wait };
  }, view);
  const [, x, y] = places[0];
  assert.ok(x > slot.x && x < slot.x + slot.width && y > slot.y && y < slot.y + slot.height, 'it begins on the page');
  // Nothing jumps, even where a slow computer drew few pictures.
  for (let i = 1; i < places.length; i++) {
    const [before, now] = [places[i - 1], places[i]];
    const speed = (Math.hypot(now[1] - before[1], now[2] - before[2]) / Math.max(16, now[0] - before[0])) * 1000;
    assert.ok(speed < 1200, `${speed} pixels per second after ${now[0] - places[0][0]}`);
  }
  assert.ok(parseFloat(wait) > 0, 'it falls when it has come there');
  assert.equal(await page.locator('.sui-flow-photo:not([data-ahead])').count(), 0);
  assert.deepEqual(errors, []);
});

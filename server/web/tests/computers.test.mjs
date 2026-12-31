// The computers in a real browser against the stand-in server, from the committed dist/.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, { path = '/app/computers', prepare = () => {} } = {}) {
  const server = await serve();
  prepare(server.state);
  const page = await browser.newPage({ locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await page.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(server.url + path);
  const asked = () => server.state.changes.map(({ path, same }) => [path.split('/').pop(), same]);
  return { page, state: server.state, asked };
}
const button = (page, name) => page.getByRole('button', { name, exact: true });

test('the first computer is explained, and connected by its number', async (t) => {
  const { page, state, asked } = await open(t, { prepare: ({ computers }) => (computers.facts.computers = []) });
  await page.getByRole('heading', { name: '첫 컴퓨터 연결하기' }).waitFor();
  await page.getByText('http://muselens.invalid:8081').waitFor();
  // Nobody has to press anything to see that it asks.
  state.computers.asks();
  await page.getByText('043 741').waitFor();
  await button(page, '수락').click();
  await page.getByRole('list', { name: '연결된 컴퓨터' }).getByText('거실 Mac').waitFor();
  assert.equal(await page.getByText('043 741').count(), 0);
  assert.deepEqual(asked(), [['accept', undefined]]);
});

test('a new computer gets the app from here, or from GitHub until the server has one', async (t) => {
  const { page, state } = await open(t);
  const app = page.getByRole('link', { name: 'Windows용 앱 0.00.51 (150.0MB)' });
  await page.getByRole('heading', { name: '컴퓨터 더 연결하기' }).waitFor();
  assert.equal(await app.count(), 0);
  const newest = page.getByRole('link', { name: 'GitHub에서 앱 받기' });
  assert.match(await newest.getAttribute('href'), /^https:\/\/github\.com\/.+\/releases\/latest$/);
  const file = 'MuseLens-Windows-Setup.exe';
  state.computers.facts.installers = [{ os_name: 'windows', version: '0.00.51', file, bytes: 150_000_000 }];
  await app.waitFor();
  assert.equal(await app.getAttribute('href'), `/web/v1/computers/installers/${file}`);
  assert.equal(await newest.count(), 0);
  // Its words are longer than the smallest phone is wide.
  await page.setViewportSize({ width: 320, height: 700 });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
});

test('a computer that asks is told of on every screen at home, and never outside', async (t) => {
  const { page } = await open(t, { path: '/app/progress', prepare: ({ computers }) => computers.asks() });
  await page.getByText('새 컴퓨터가 연결을 기다립니다: 거실 Mac').waitFor();
  await page.getByRole('link', { name: '번호 확인하기' }).click();
  await page.waitForURL('**/app/computers');
  await page.getByText('043 741').waitFor();
  const outside = await open(t, {
    path: '/app/progress',
    prepare: (state) => {
      state.home = false;
      state.computers.asks();
    },
  });
  await outside.page.getByText('컴퓨터 3대가').waitFor();
  assert.equal(await outside.page.getByRole('link', { name: '컴퓨터' }).count(), 0);
  assert.equal(await outside.page.getByText('연결을 기다립니다').count(), 0);
});

test('the owner says whether it is the computer of before', async (t) => {
  const { page, state, asked } = await open(t, { prepare: ({ computers }) => computers.asks({ known: true }) });
  await button(page, '같은 컴퓨터로 수락').click();
  await page.getByText('043 741').waitFor({ state: 'hidden' });
  state.computers.asks({ known: true, number: 8 });
  await button(page, '새 컴퓨터로 수락').click();
  await page.getByText('043 741').waitFor({ state: 'hidden' });
  assert.deepEqual(asked(), [['accept', state.computers.facts.computers[0].id], ['accept', undefined]]);
});

test('the same machine is accepted without a question, and another one takes the place of an old one', async (t) => {
  const { page, asked, state } = await open(t, { prepare: ({ computers }) => computers.asks({ known: true, machine: true }) });
  await page.getByText('묶음과 설정이 그대로 이어집니다').waitFor();
  assert.equal(await button(page, '새 컴퓨터로 수락').count(), 0);
  await button(page, '수락').click();
  await page.getByText('043 741').waitFor({ state: 'hidden' });
  state.computers.asks({ name: '새 노트북', number: 8 });
  await page.getByText('쓰던 컴퓨터를 바꾸는 것이면').click();
  const [, pc] = state.computers.facts.computers;
  await page.getByLabel('이제 쓰지 않는 컴퓨터').selectOption(pc.id);
  await page.getByText('작업 PC의 연결은 바로 끊깁니다').waitFor();
  await button(page, '이 컴퓨터로 바꾸기').click();
  await page.getByText('043 741').waitFor({ state: 'hidden' });
  assert.deepEqual(asked(), [['accept', undefined], ['accept', pc.id]]);
});

test('a computer gets another name, but not that of another one', async (t) => {
  const { page, asked } = await open(t);
  const dialog = page.getByRole('dialog');
  const change = dialog.getByRole('button', { name: '바꾸기', exact: true });
  await button(page, '이름 바꾸기').first().click();
  assert.equal(await change.isDisabled(), true);
  await dialog.getByLabel('새 이름').fill(' 부엌 Mac ');
  await change.click();
  await page.getByRole('list', { name: '연결된 컴퓨터' }).getByText('부엌 Mac').waitFor();
  await button(page, '이름 바꾸기').first().click();
  await dialog.getByLabel('새 이름').fill('작업 PC');
  await change.click();
  await page.getByText('다른 컴퓨터가 이미 쓰는 이름입니다').waitFor();
  assert.deepEqual(asked().map(([step]) => step), ['name', 'name']);
});

test('what becomes of the sets is asked when a computer leaves, and later of those that stayed', async (t) => {
  const { page, state } = await open(t, { prepare: ({ computers }) => computers.facts.computers.forEach((one) => (one.sets = 2)) });
  const said = [];
  const { change } = state.computers;
  state.computers.change = (path, body) => (said.push((({ request_id, ...rest }) => rest)(body)), change.call(state.computers, path, body));
  const [mac] = state.computers.facts.computers;
  await button(page, '연결 끊기').nth(1).click();
  await page.getByRole('dialog').getByLabel('주기마다 받던 묶음 2개').selectOption(mac.id);
  await page.getByRole('dialog').getByRole('button', { name: '연결 끊기' }).click();
  await page.getByText('연결을 끊은 컴퓨터 2대').click();
  await button(page, '묶음 옮기기').click();
  const go = page.getByRole('dialog').getByRole('button', { name: /^묶음 (옮기기|지우기)$/ });
  assert.equal(await go.isDisabled(), true);
  await page.getByRole('dialog').getByLabel('주기마다 받던 묶음 2개').selectOption('end');
  await go.click();
  await page.getByRole('dialog').waitFor({ state: 'hidden' });
  await page.waitForFunction(() => !document.body.innerText.includes('묶음 옮기기'));
  assert.deepEqual(said, [{ sets_to: mac.id }, { sets_end: true }]);
});

test('a request that ended meanwhile is not taken, and says so', async (t) => {
  const { page, state } = await open(t, { prepare: ({ computers }) => computers.asks() });
  await page.getByText('043 741').waitFor();
  state.computers.facts = { ...state.computers.facts, waiting: [] };
  await button(page, '거절').click();
  await page.getByText('이 연결 요청은 이미 끝났습니다').waitFor();
});

test('a computer is disconnected only after a second question', async (t) => {
  const { page, asked } = await open(t);
  const connected = page.getByRole('list', { name: '연결된 컴퓨터' });
  await connected.getByRole('listitem').filter({ hasText: '작업 PC' }).getByRole('button', { name: '연결 끊기' }).click();
  const question = page.getByRole('dialog');
  await question.getByRole('button', { name: '그대로 두기' }).click();
  assert.deepEqual(asked(), []);
  await connected.getByRole('listitem').filter({ hasText: '작업 PC' }).getByRole('button', { name: '연결 끊기' }).click();
  await question.getByRole('button', { name: '연결 끊기' }).click();
  await page.getByText('연결을 끊은 컴퓨터 2대').waitFor();
  assert.equal(await connected.getByText('작업 PC').count(), 0);
  assert.deepEqual(asked(), [['disconnect', undefined]]);
});

test('a computer says how it stands, and is asked to pause from here', async (t) => {
  const said = { stands: 'working', words: '받는 중', takes: ['pause', 'of_a_newer_app'] };
  const { page, state, asked } = await open(t, { prepare: ({ computers }) => (computers.facts.computers[1].said = said) });
  const pc = page.getByRole('list', { name: '연결된 컴퓨터' }).getByRole('listitem').filter({ hasText: '작업 PC' });
  await pc.getByText('받는 중').waitFor();
  assert.equal(await page.getByRole('button', { name: '일시정지' }).count(), 1, 'only of the one that takes it');
  await pc.getByRole('button', { name: '일시정지' }).click();
  await pc.getByText('일시정지하는 중').waitFor();
  assert.equal(await pc.getByRole('button', { name: '일시정지' }).count(), 0, 'it is asked once');
  assert.deepEqual(asked().map(([step]) => step), ['order']);
  const { computers } = state.computers.facts;
  Object.assign(computers[1], { said, ordered: { order: 'pause', state: 'unheard', at: new Date().toISOString() } });
  await pc.getByText('작업 PC의 답이 없어 일시정지를 하지 않았습니다').waitFor();
  Object.assign(computers[1], { said: { stands: 'needs_you', words: '로그인 필요', takes: [] }, ordered: null });
  await pc.getByText('로그인 필요').waitFor();
});

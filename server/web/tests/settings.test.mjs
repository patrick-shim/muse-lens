// What the server keeps for the computers, in a real browser against the stand-in server.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, view = 'collecting') {
  const server = await serve();
  const page = await browser.newPage({ locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await page.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(`${server.url}/app/settings?view=${view}`);
  await page.locator('.sui-panel').first().waitFor();
  const asked = () => server.state.changes.map(({ path, method: _, request_id: __, ...body }) => [path.split('/').pop(), body]);
  return { page, desk: server.state.settings, records: server.state.records, asked };
}
const pick = (page, group, name) => page.getByRole('radiogroup', { name: group }).getByRole('radio', { name }).click();
const row = (page, words) => page.locator('.sui-setting', { hasText: words });

test('the limit of a day, the hours and the photos are chosen for all computers', async (t) => {
  const { page, asked } = await open(t);
  await pick(page, '하루 한도', '중간 500');
  await page.getByText('하루 최대 500개입니다').waitFor();
  await page.getByText(/컴퓨터마다 09:00~10:00 사이의 정해진 때에 하루를 시작합니다/).waitFor();
  // One that did not begin its day yet is let begin, and then has no button any more.
  await row(page, /1월 2일 09:34에 스스로 하루를 시작합니다/).getByRole('button', { name: '지금 시작' }).click();
  await page.getByRole('button', { name: '지금 시작' }).waitFor({ state: 'detached' });
  await page.getByRole('button', { name: '시간 바꾸기' }).click();
  // No time of the night is offered.
  const offered = (name) => page.getByRole('combobox', { name }).locator('option').allTextContents();
  assert.equal((await offered('1번째 시작'))[0], '08:00');
  assert.equal((await offered('2번째 끝')).at(-1), '22:00');
  await page.getByRole('button', { name: '하루 전체' }).click();
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await page.getByText(/08:00~22:00에만 받습니다.* 컴퓨터마다 08:00~10:00 사이/).waitFor();
  await pick(page, '받을 사진', '조금이라도 보이면 모두');
  await page.getByRole('radio', { name: '조금이라도 보이면 모두', checked: true }).waitFor();
  assert.deepEqual(asked(), [
    ['speed', { change: { speed: 'normal' } }],
    ['speed', { change: { begin_now: { computer: '00000000-0000-4000-8000-000000000002' } } }],
    ['speed', { change: { hours: { on: true, windows: [{ from: 480, to: 1320 }] } } }],
    ['photo-choice', { change: { choice: 'any_trace' } }],
  ]);
});

test('new dates keep the photos that were chosen after the page was opened, here or elsewhere', async (t) => {
  const { page, records } = await open(t);
  const used = () => records.facts('/configuration').document;
  await page.getByRole('radiogroup', { name: '받을 사진' }).waitFor();
  await page.waitForLoadState('networkidle');
  await pick(page, '받을 사진', '조금이라도 보이면 모두');
  await page.getByRole('link', { name: /날짜와 포스트/ }).first().click();
  // The page shows the version that the choice made.
  await page.getByText('버전 4', { exact: true }).waitFor();
  await pick(page, '프로필마다 받을 최근 포스트', '200');
  // An app chooses again and another window sets the last day, which this page does not know.
  records.choosesPhotos('person');
  const { document } = records.facts('/configuration');
  const { id } = records.change('/configuration', { document: { ...document, selection: { ...document.selection, date_to: '2026-06-30' } } }).body;
  records.change(`/configuration/${id}/activate`, {});
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await page.getByText('버전 7', { exact: true }).waitFor();
  assert.equal(used().processing.photos, 'person');
  assert.equal(used().run.scan_post_limit, 200);
  assert.deepEqual(used().selection, { date_from: '2026-01-01', date_to: '2026-06-30' });
});

test('the day is counted anew only after a second word', async (t) => {
  const { page, asked } = await open(t);
  await page.getByText('최근 24시간에 포스트 182개, 목록 14번').waitFor();
  await page.getByRole('button', { name: '다시 세기' }).click();
  await page.getByRole('button', { name: '그대로 두기' }).click();
  assert.deepEqual(asked(), []);
  await page.getByRole('button', { name: '다시 세기' }).click();
  await page.getByRole('button', { name: '0부터 다시 세기' }).click();
  await page.getByText('1월 2일 12:04부터 다시 세어 포스트 0개').waitFor();
  assert.deepEqual(asked(), [['speed', { change: { count: 'anew' } }]]);
});

test('developer mode begins only after a second word, tells what still holds, and is turned off by one press', async (t) => {
  const { page, desk, asked } = await open(t);
  const mode = page.getByRole('switch', { name: '개발 모드' });
  await mode.click();
  await page.getByRole('button', { name: '켜지 않기' }).click();
  assert.deepEqual(asked(), []);
  // Instagram refused requests a while ago.
  desk.refuses = 'developing_waits';
  await mode.click();
  await page.getByRole('button', { name: '켜기', exact: true }).click();
  await page.getByText('지금은 개발 모드를 켤 수 없습니다').waitFor();
  desk.refuses = undefined;
  await mode.click();
  await page.getByRole('button', { name: '켜기', exact: true }).click();
  await page.getByText('한 시간에 최대 150개').waitFor();
  await mode.click();
  await page.getByText('시험할 때 씁니다').waitFor();
  assert.deepEqual(asked().slice(-2), [['speed', { change: { developing: 'begin' } }], ['speed', { change: { developing: 'end' } }]]);
});

test('a setting holds for all computers, for one of them, and for all again', async (t) => {
  const { page, asked } = await open(t, 'apps');
  const computer = '00000000-0000-4000-8000-000000000002';
  await row(page, '화면 밝기').getByText('따로 정한 컴퓨터: 작업 PC').waitFor();
  await page.getByRole('switch', { name: '메뉴 아래 계기판 보기' }).click();
  const places = page.getByRole('combobox', { name: '설정할 컴퓨터' });
  // One that is not connected any more is not offered.
  assert.deepEqual(await places.locator('option').allTextContents(), ['모든 컴퓨터', '거실 Mac', '작업 PC']);
  await places.selectOption('작업 PC');
  await page.getByRole('switch', { name: '메뉴 아래 계기판 보기', checked: false }).waitFor();
  await row(page, '화면 밝기').getByRole('button', { name: '공통 값 쓰기' }).click();
  await row(page, '화면 밝기').getByRole('radio', { name: '시스템', checked: true }).waitFor();
  await pick(page, '쓰지 않으면 창 최소화하기', '3분');
  await row(page, '쓰지 않으면 창 최소화하기').getByText('작업 PC에만 따로 정했습니다').waitFor();
  await page.goto(page.url().replace('view=apps', 'view=captions'));
  await places.selectOption('작업 PC');
  await page.getByRole('button', { name: '자세한 설정' }).click();
  const address = page.getByRole('textbox', { name: /Ollama를 찾을 주소/ });
  await address.fill('http://127.0.0.1:12000');
  await address.press('Enter');
  await row(page, 'Ollama를 찾을 주소').getByText('작업 PC에만').waitFor();
  assert.deepEqual(asked(), [
    ['app-settings', { settings: { ticker: false } }],
    ['app-settings', { settings: { theme: null }, computer }],
    ['app-settings', { settings: { auto_minimize: 3 }, computer }],
    ['app-settings', { settings: { ollama_address: 'http://127.0.0.1:12000' }, computer }],
  ]);
});

test('what is refused is told, and the page shows what still holds', async (t) => {
  const { page, desk } = await open(t);
  desk.refuses = 'conflict';
  await pick(page, '하루 한도', '보수 300');
  await page.locator('.sui-notice').waitFor();
  await page.getByRole('radio', { name: '공격적 1,000', checked: true }).waitFor();
});

test('the password changes with the one before and leads to signing in', async (t) => {
  const { page, asked } = await open(t, 'security');
  const field = (name) => page.getByRole('textbox', { name, exact: true });
  const button = page.getByRole('button', { name: '비밀번호 바꾸기', exact: true });
  await field('지금 비밀번호').fill('not-the-password');
  await field('새 비밀번호').fill('a-password-that-is-long');
  await field('새 비밀번호 한 번 더').fill('another-one');
  await page.getByText('위의 새 비밀번호와 다릅니다').waitFor();
  assert.equal(await button.isDisabled(), true);
  await field('새 비밀번호 한 번 더').fill('a-password-that-is-long');
  await button.click();
  await page.getByText('지금 비밀번호가 맞지 않습니다').waitFor();
  await field('지금 비밀번호').fill('the-password-now');
  await button.click();
  await page.waitForURL('**/login?next=/app/settings?view=security');
  const sent = (current) => ['password', { current, new: 'a-password-that-is-long' }];
  assert.deepEqual(asked(), [sent('not-the-password'), sent('the-password-now')]);
});

// What the owner does in an unusual order or while something is slow or away: quick presses,
// answers that come late or never, a session that ends. From the committed dist/.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

const DESKTOP = { viewport: { width: 1600, height: 1000 } };
let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, address, prepare = async () => {}) {
  const server = await serve({ profiles: 60 });
  const context = await browser.newContext({ ...DESKTOP, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  context.setDefaultTimeout(12_000);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await context.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await prepare(page, server);
  await page.goto(`${server.url}${address}`);
  await page.locator('h1').waitFor();
  return { page, server, state: server.state };
}
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
/** Until this holds. What then fails says more than a time that is over. */
const until = async (holds) => {
  for (const end = Date.now() + 15_000; !(await holds()) && Date.now() < end; ) await wait(50);
};
const button = (page, name) => page.getByRole('button', { name, exact: true });
const link = (page, name) => page.getByRole('navigation', { name: '메뉴' }).first().getByRole('link', { name, exact: true });
const viewer = (page) => page.getByRole('dialog', { name: '사진 크게 보기' });
/** Answers of these requests come late. */
const slow = (page, address, ms) =>
  page.route(address, async (route) => {
    await wait(ms);
    await route.continue().catch(() => {});
  });

test('a late answer about the photo before does not take the place of this one', async (t) => {
  const { page } = await open(t, '/app/gallery?view=all&photo=349', (page) => slow(page, /photos\/349$/, 1200));
  await page.locator('.gal-tile').nth(3).waitFor({ state: 'attached' });
  await page.keyboard.press('ArrowRight');
  await page.waitForURL(/photo=348/);
  await viewer(page).getByRole('heading', { name: '사진 정보' }).waitFor();
  await wait(1800);
  assert.equal(await viewer(page).getByRole('heading', { name: '사진 정보' }).count(), 1);
});

test('a list that cannot go on is not asked for without a pause', async (t) => {
  let asked = 0;
  const { page } = await open(t, '/app/gallery?view=all&photo=291', (page) =>
    page.route(/photos\?.*cursor/, (route) => {
      asked += 1;
      return route.fulfill({ status: 503, json: { code: 'database_unavailable', message: '', retryable: true } });
    }),
  );
  await viewer(page).getByRole('heading', { name: '사진 정보' }).waitFor();
  await until(() => asked >= 1);
  await wait(1500);
  assert.ok(asked >= 1 && asked < 4, `asked ${asked} times`);
});

test('a second press on the way back closes the photo and nothing else', async (t) => {
  const { page } = await open(t, '/app/profiles');
  await link(page, '갤러리').click();
  await page.locator('.gal-tile button').first().click();
  await viewer(page).waitFor();
  await page.locator('.gal-bar button').evaluate((element) => {
    element.click();
    element.click();
  });
  await wait(500);
  assert.equal(new URL(page.url()).pathname, '/app/gallery');
  assert.equal(await viewer(page).count(), 0);
});

test('a photo that is opened while a word is still being looked for stays open', async (t) => {
  const { page } = await open(t, '/app/gallery?view=all');
  await page.locator('.gal-tile').first().waitFor();
  await page.getByLabel('캡션 찾기').fill('coral');
  await page.locator('.gal-tile button').first().click();
  await wait(800);
  assert.equal(await viewer(page).count(), 1);
  await page.keyboard.press('Escape');
  // And the word is looked for afterwards.
  await page.waitForURL(/q=coral/);
});

test('what was written is there after signing in again, and the way back is the same photo', async (t) => {
  const { page, state } = await open(t, '/app/gallery?view=all&photo=349');
  await button(page, '직접 수정').click();
  await page.getByLabel('새로 쓰는 캡션').fill('words that nobody saved yet');
  state.signedIn = false;
  await button(page, '저장').click();
  await viewer(page).getByText('로그인이 끝났습니다').first().waitFor();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  const again = page.getByRole('link', { name: '다시 로그인' });
  await again.waitFor();
  const back = new URL(await again.getAttribute('href'), page.url()).searchParams.get('next');
  assert.match(back, /^\/app\/gallery\?view=all/);
  state.signedIn = true;
  await page.goto(new URL('/app/gallery?view=all&photo=349', page.url()).href);
  await button(page, '직접 수정').click();
  assert.equal(await page.getByLabel('새로 쓰는 캡션').inputValue(), 'words that nobody saved yet');
});

test('signing in again in another window brings this one back', async (t) => {
  const { page, server, state } = await open(t, '/app/progress');
  await page.getByText('실시간').waitFor();
  state.signedIn = false;
  server.cut();
  await page.getByText('로그인 필요').waitFor();
  state.signedIn = true;
  await page.getByText('실시간').waitFor();
});

test('files on their way arrive in the list, however slowly it is read', async (t) => {
  const { page, state } = await open(t, '/app/cleanup?view=trash');
  const back = page.getByRole('button', { name: 'IMG_0007.jpg 되돌리기' });
  await back.waitFor();
  state.cleanup.delay = 4500;
  await slow(page, /v1\/trash\?/, 3400);
  await back.click();
  await back.waitFor({ state: 'detached', timeout: 20_000 });
});

test('a question that was answered is not answered twice', async (t) => {
  const { page, state } = await open(t, '/app/cleanup?view=same');
  await button(page, '고른 것만 남기기').click();
  await slow(page, /duplicates\/same\?/, 1000);
  const yes = button(page, '휴지통으로 옮기기');
  await yes.click();
  await wait(400);
  await yes.click({ timeout: 300 }).catch(() => {});
  await wait(1500);
  assert.equal(state.changes.filter(({ path }) => path.endsWith('/keep-one')).length, 1);
});

test('the server is asked again soon after it could not answer', async (t) => {
  const { page, server } = await open(t, '/app/progress');
  await page.getByText('실시간').waitFor();
  await page.route('**/web/v1/progress', (route) => route.fulfill({ status: 503, json: { code: 'database_unavailable', message: '', retryable: true } }));
  server.push({ kind: 'progress', id: '1' });
  const said = page.getByText('잠시 뒤에 다시 읽습니다.');
  await said.waitFor();
  await page.unroute('**/web/v1/progress');
  await said.waitFor({ state: 'detached', timeout: 15_000 });
});

test('a refusal is about the last press, not about the next visit', async (t) => {
  const { page, state } = await open(t, '/app/computers');
  state.computers.asks({ name: '작업 노트북' });
  const accept = button(page, '수락');
  await accept.waitFor();
  await page.route('**/accept', (route) => route.fulfill({ status: 409, json: { code: 'conflict', message: '', retryable: false } }));
  await accept.click();
  await page.locator('.cmp [class*=notice]').first().waitFor();
  await link(page, '프로필').click();
  await page.getByRole('link', { name: /^컴퓨터/ }).first().click();
  await page.locator('.cmp').waitFor();
  assert.equal(await page.locator('.cmp > [class*=notice]').count(), 0);
});

test('two settings of the check changed at once are both kept, and a refused one is not shown', async (t) => {
  const { page, state } = await open(t, '/app/cleanup?view=nas');
  const time = page.getByLabel('모든 사진을 다시 읽기 시작할 시각');
  if (!(await time.count())) await page.getByRole('switch', { name: '정한 시각에 확인' }).click();
  await time.waitFor();
  await slow(page, '**/archive-check/schedule', 300);
  await time.fill('05:30');
  await page.getByText('6시간', { exact: true }).click();
  await until(() => state.nas.facts.schedule.full_at === 330 && state.nas.facts.schedule.every_hours === 6);
  assert.equal(state.nas.facts.schedule.full_at, 330);
  assert.equal(state.nas.facts.schedule.every_hours, 6);
  await page.unroute('**/archive-check/schedule');
  await page.route('**/archive-check/schedule', (route) => route.fulfill({ status: 503, json: { code: 'database_unavailable', message: '', retryable: true } }));
  await time.fill('07:10');
  await time.blur();
  await until(async () => (await time.inputValue()) === '05:30');
  assert.equal(await time.inputValue(), '05:30');
});

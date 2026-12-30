// Every screen with the keyboard alone, on a desktop and in a window as narrow as a phone.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { keyboardTroubles } from '../../../ui/tests/keyboard.mjs';
import { ComputerDesk } from './computers.mjs';
import { NasCheck } from './nas.mjs';
import { serve } from './server.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

/** The address, what is there when it is read, and what is pressed. */
const PLACES = [
  ['', /컴퓨터 3대가/],
  ['/profiles', /프로필 1,000개/, 'demo_dahye_0008'],
  ['/profiles', /프로필 1,000개/, '프로필 추가'],
  ['/gallery?view=today', /chestnut long/],
  ['/gallery?view=today', /chestnut long/, '프로필 전체'],
  ['/gallery?view=today&photo=348', /chestnut long/],
  ['/cleanup?view=same', /남길 사진/],
  ['/cleanup?view=similar', /가장 큼/],
  ['/cleanup?view=trash', /되돌리기/],
  ['/cleanup?view=trash', /되돌리기/, '아주 지울 사진 고르기'],
  ['/cleanup?view=nas', /마지막 결과/],
  ['/computers', /043 741/],
  ['/collections?view=now', /demo_haru_0001/],
  ['/collections?view=history', /demo_/],
  ['/server?view=health', /서버 0.00.12/],
  ['/server?view=storage', /새 사진을 여기에 저장/],
  ['/server?view=changes', /수집을 시작함/],
  ['/settings?view=collecting', /컴퓨터에서/],
  ['/settings?view=collecting', /컴퓨터에서/, '시간 바꾸기'],
  ['/settings?view=range', /날짜와 포스트/],
  ['/settings?view=captions', /캡션이 없는 사진/, '자세한 설정'],
  ['/settings?view=apps', /화면과 창/],
  ['/settings?view=logs', /로그/, '자세한 설정'],
  ['/settings?view=security', /새 비밀번호/],
  ['/progress', /컴퓨터 3대가/, '이동'],
];
for (const [address, words, press] of PLACES)
  test(`the keyboard reaches everything: ${address || '/'} ${press ?? ''}`, async (t) => {
    const server = await serve();
    server.state.nas = new NasCheck();
    server.state.computers = new ComputerDesk();
    server.state.computers.asks({ known: true });
    t.after(() => server.close());
    for (const width of [1440, 390]) {
      const page = await browser.newPage({ viewport: { width, height: 860 }, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
      page.setDefaultTimeout(10_000);
      await page.goto(`${server.url}/app${address}`);
      await page.getByText(words).first().waitFor();
      if (press) await page.getByRole('button', { name: press }).first().click();
      await page.waitForTimeout(400);
      assert.deepEqual(await keyboardTroubles(page), [], `${width} px`);
      await page.close();
    }
  });

test('a new profile is typed at once', async (t) => {
  const server = await serve();
  const page = await browser.newPage({ locale: 'ko-KR' });
  t.after(async () => (await page.close(), server.close()));
  await page.goto(`${server.url}/app/profiles`);
  await page.getByRole('button', { name: '프로필 추가' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('dialog').waitFor();
  await page.keyboard.type('demo_new');
  assert.equal(await page.getByRole('dialog').getByLabel('인스타그램 이름').inputValue(), 'demo_new');
});

test('a screen with nothing in it says what to do next', async (t) => {
  const server = await serve();
  const page = await browser.newPage({ locale: 'ko-KR' });
  page.setDefaultTimeout(10_000);
  t.after(async () => (await page.close(), server.close()));
  server.state.progress.computers = [];
  await page.goto(`${server.url}/app`);
  await page.getByRole('link', { name: '컴퓨터 연결하기' }).waitFor();

  // A search that finds nothing leads back to all of the photos.
  await page.goto(`${server.url}/app/gallery?view=all`);
  await page.getByRole('searchbox', { name: '캡션 찾기' }).fill('no such words');
  await page.getByRole('button', { name: '모든 사진 보기' }).click();
  await page.locator('[id^="photo-"]').first().waitFor();
  assert.equal(await page.getByRole('searchbox', { name: '캡션 찾기' }).inputValue(), '');

  await page.route('**/web/v1/photos?*', (route) => route.fulfill({ json: { photos: [], next: null } }));
  await page.goto(`${server.url}/app/gallery?view=all`);
  await page.getByRole('link', { name: '컴퓨터 보기' }).waitFor();
});

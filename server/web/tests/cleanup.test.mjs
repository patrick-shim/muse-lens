// Tidying up in a real browser against the stand-in server, from the committed dist/.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const DESKTOP = { viewport: { width: 1600, height: 1000 } };
let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, address, device = DESKTOP, prepare = () => {}) {
  const server = await serve();
  prepare(server.state);
  const context = await browser.newContext({ ...device, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  context.setDefaultTimeout(10_000);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    if (message.type() === 'error' && !message.text().startsWith('Failed to load resource')) errors.push(message.text());
  });
  t.after(async () => {
    await context.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(`${server.url}/app/${address}`);
  await page.locator('h1').first().waitFor();
  return { page, server, state: server.state };
}
const title = (page, words) => page.getByRole('heading', { level: 1, name: words, exact: true }).waitFor();
const button = (page, name) => page.getByRole('button', { name, exact: true });
const moves = (state) => state.changes.filter(({ path }) => /duplicates|trash/.test(path));

test('every view fits a desktop and small phones', async (t) => {
  for (const device of [DESKTOP, { viewport: { width: 1000, height: 700 } }, PHONE, { ...PHONE, viewport: { width: 320, height: 640 } }])
    for (const [view, name] of [['same', '똑같은 사진 6묶음'], ['similar', '비슷한 사진 3묶음'], ['trash', '휴지통 2장'], ['nas', 'NAS 확인']]) {
      const { page } = await open(t, `cleanup?view=${view}`, device);
      await title(page, name);
      await page.locator('.cln-picture, .cln-numbers').first().waitFor();
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${view} ${device.viewport.width}`);
    }
});

test('only the files of the question move, and only after a yes', async (t) => {
  const { page, state } = await open(t, 'cleanup');
  await title(page, '똑같은 사진 6묶음');
  const copies = page.locator('.cln-copy').getByRole('radio');
  assert.equal(await copies.count(), 3);
  assert.equal(await copies.first().isChecked(), true);
  // The owner keeps another one than the one suggested.
  await page.locator('.cln-copy').nth(1).locator('label').click();
  await button(page, '고른 것만 남기기').click();
  const question = page.getByRole('dialog', { name: '파일 2개를 휴지통으로 옮길까요?' });
  await question.getByText('IMG_8841.jpg').waitFor();
  await question.getByRole('button', { name: '취소' }).click();
  assert.deepEqual(moves(state), []);

  const photo = state.gallery.photos[0];
  const [first, second, third] = photo.files;
  await button(page, '고른 것만 남기기').click();
  await question.getByRole('button', { name: '휴지통으로 옮기기' }).click();
  await title(page, '똑같은 사진 5묶음');
  const [sent] = moves(state);
  assert.deepEqual([sent.photo, sent.keep, sent.trash], [photo.id, second.place, [first.place, third.place]]);
  assert.deepEqual(photo.files.map((file) => Boolean(file.trashed)), [true, false, true]);
  // The next photo is there to decide about, with its own first file.
  assert.equal(await copies.count(), 2);
  assert.equal(await copies.first().isChecked(), true);

  await page.getByRole('radio', { name: '휴지통' }).click();
  await title(page, '휴지통 4장');
  await page.getByRole('button', { name: `${first.name} 되돌리기` }).click();
  await title(page, '휴지통 3장');
  assert.equal(first.trashed, undefined);
});

test('files leave the trash for good only when they were chosen, and after a second yes', async (t) => {
  const { page, state } = await open(t, 'cleanup?view=trash');
  await title(page, '휴지통 2장');
  await button(page, '아주 지울 사진 고르기').click();
  // Nothing can be taken back meanwhile, so neither is pressed for the other.
  assert.equal(await page.getByRole('button', { name: /되돌리기/ }).count(), 0);
  assert.equal(await button(page, '아주 지우기').isDisabled(), true);
  await page.getByText('demo_500_01.jpg').click();
  await page.getByText('1장, 1.2MB', { exact: true }).waitFor();
  await button(page, '아주 지우기').click();
  const question = page.getByRole('dialog', { name: '사진 1장을 아주 지울까요?' });
  await question.getByText('되돌릴 수 없습니다.').waitFor();
  await question.getByText('1장은 NAS에 이것뿐입니다').waitFor();
  const yes = question.getByRole('button', { name: '아주 지우기' });
  assert.equal(await yes.isDisabled(), true);
  await question.getByRole('button', { name: '취소' }).click();
  assert.deepEqual(moves(state), []);

  // The yes is not remembered from one question to the next.
  await button(page, '보이는 사진 모두').click();
  await button(page, '아주 지우기').click();
  const both = page.getByRole('dialog', { name: '사진 2장을 아주 지울까요?' });
  await both.getByText('1장은 다시 받아질 수 있습니다').waitFor();
  await both.getByRole('switch').check();
  await both.getByRole('button', { name: '취소' }).click();
  await page.getByText('IMG_0007.jpg').click();
  await button(page, '아주 지우기').click();
  assert.equal(await yes.isDisabled(), true);
  await question.getByRole('switch').check();
  await yes.click();
  await title(page, '휴지통 1장');
  const [sent, ...more] = moves(state);
  assert.equal(more.length, 0);
  assert.equal(sent.path, '/web/v1/trash/delete');
  assert.equal(sent.places.length, 1);
  await page.getByText('IMG_0007.jpg').waitFor();
  await button(page, 'IMG_0007.jpg 되돌리기').waitFor();
});

test('a file that is not in the trash any more keeps the others from going', async (t) => {
  const { page, state } = await open(t, 'cleanup?view=trash');
  await title(page, '휴지통 2장');
  await button(page, '아주 지울 사진 고르기').click();
  await button(page, '보이는 사진 모두').click();
  state.gallery.photos[41].files[1].trashed = undefined;
  await button(page, '아주 지우기').click();
  await page.getByRole('dialog').getByRole('switch').check();
  await page.getByRole('dialog').getByRole('button', { name: '아주 지우기' }).click();
  await page.getByText('그사이 이 사진의 파일이 바뀌었습니다').waitFor();
  await title(page, '휴지통 1장');
});

test('files that are to stay are not asked about again', async (t) => {
  const { page, state } = await open(t, 'cleanup');
  await title(page, '똑같은 사진 6묶음');
  await button(page, '모두 그대로 두기').click();
  await title(page, '똑같은 사진 5묶음');
  const [kept] = moves(state);
  assert.deepEqual(kept.places, state.gallery.photos[0].files.map((file) => file.place));
  assert.equal(state.gallery.photos[0].files.some((file) => file.trashed), false);
});

test('a refusal and a move that failed are told in words', async (t) => {
  const { page, state } = await open(t, 'cleanup');
  await title(page, '똑같은 사진 6묶음');
  // Somebody took a file away while the page was open.
  state.gallery.photos[0].files[1].trashed = new Date().toISOString();
  await button(page, '고른 것만 남기기').click();
  await button(page, '휴지통으로 옮기기').click();
  await page.getByText('그사이 이 사진의 파일이 바뀌었습니다').waitFor();
  await page.waitForFunction(() => document.querySelectorAll('.cln-copy').length === 2);
  state.cleanup.fails = 'file_in_use';
  await button(page, '고른 것만 남기기').click();
  await button(page, '휴지통으로 옮기기').click();
  await page.locator('.cln-list button').first().click();
  await page.locator('.cln-copy').getByText('다른 프로그램이 파일을 쓰고 있습니다').waitFor();
});

test('photos that look alike are only shown, opened, or told apart', async (t) => {
  const { page, state } = await open(t, 'cleanup?view=similar');
  await title(page, '비슷한 사진 3묶음');
  assert.equal(await page.getByRole('button', { name: /휴지통|남기기/ }).count(), 0);
  assert.equal(await page.getByText('가장 큼').count(), 3);
  await button(page, '서로 다른 사진').first().click();
  await title(page, '비슷한 사진 2묶음');
  assert.equal(moves(state)[0].photos.length, 3);
  await page.locator('a.cln-picture').first().click();
  await page.getByRole('dialog', { name: '사진 크게 보기' }).waitFor();
  await page.goBack();
  await title(page, '비슷한 사진 2묶음');
});

test('the last file of an opened photo goes only after a warning, and the photo leaves the list', async (t) => {
  const { page, state } = await open(t, 'gallery?view=today&photo=348');
  const photo = state.gallery.photos[1];
  await button(page, '휴지통으로').click();
  const question = page.getByRole('dialog', { name: '이 파일을 휴지통으로 옮길까요?' });
  await question.getByText('NAS에 이 사진은 이것뿐이라').waitFor();
  // Keys and Escape belong to the question and not to the photo behind it.
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Escape');
  await question.waitFor({ state: 'hidden' });
  assert.match(page.url(), /photo=348/);
  assert.deepEqual(moves(state), []);
  await button(page, '휴지통으로').click();
  await question.getByRole('button', { name: '휴지통으로 옮기기' }).click();
  await page.getByText('휴지통에 있음').waitFor();
  assert.deepEqual([moves(state)[0].place, moves(state)[0].last], [photo.files[0].place, true]);
  await page.locator('.gal-bar button').click();
  await page.locator('#photo-349').waitFor();
  await page.waitForFunction(() => !document.getElementById('photo-348'));
});

test('away from home there is nothing to tidy up', async (t) => {
  const { page } = await open(t, 'progress', DESKTOP, (state) => (state.home = false));
  await button(page, '프로필').first().waitFor();
  assert.equal(await button(page, '사진 정리').count(), 0);
  // The old screens are closed there as well.
  assert.equal(await page.getByRole('link', { name: '이전 관리 화면' }).count(), 0);
  const { page: home } = await open(t, 'progress', DESKTOP);
  await home.getByRole('link', { name: '이전 관리 화면' }).waitFor();
});

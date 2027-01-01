// The gallery in a real browser against the stand-in server, from the committed dist/.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const DESKTOP = { viewport: { width: 1600, height: 1000 } };
let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, address = '', device = DESKTOP, prepare = () => {}) {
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
  await page.goto(`${server.url}/app/gallery${address}`);
  await page.locator('h1').waitFor();
  return { page, server, gallery: server.state.gallery };
}
const tiles = (page) => page.getByRole('list', { name: '사진', exact: true }).getByRole('listitem');
const title = (page, words) => page.getByRole('heading', { level: 1, name: words, exact: true }).waitFor();
const button = (page, name) => page.getByRole('button', { name, exact: true });
/** The caption that counts, as the page shows it. */
const caption = (page) => page.locator('.gal-caption');

test('the gallery fits, its rows are straight, and it goes on to the last photo', async (t) => {
  for (const device of [DESKTOP, PHONE, { ...PHONE, viewport: { width: 320, height: 640 } }]) {
    const { page } = await open(t, '?view=all', device);
    await title(page, '전체, 349장');
    await tiles(page).first().waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    const rows = await tiles(page).evaluateAll((all) => {
      const rows = new Map();
      // The browser may not have placed the photos of a group that is far away.
      const groups = document.querySelectorAll('.gal-rows');
      for (const group of groups) group.style.contentVisibility = 'visible';
      for (const [at, tile] of all.slice(0, 40).entries()) {
        const { top, right, width } = tile.getBoundingClientRect();
        const row = rows.get(Math.round(top)) ?? { heights: [], right: 0, said: '' };
        row.said += ` ${at}: top ${top}, width ${width};`;
        row.heights.push(tile.querySelector('.gal-picture').getBoundingClientRect().height);
        row.right = Math.max(row.right, right);
        rows.set(Math.round(top), row);
      }
      for (const group of groups) group.style.contentVisibility = '';
      return [...rows.values()];
    });
    for (const { heights, right, said } of rows.slice(0, -1)) {
      assert.ok(Math.max(...heights) - Math.min(...heights) < 6, `heights ${heights} at ${device.viewport.width},${said}`);
      // One tall photo alone in a row of a phone keeps a sensible height instead.
      if (heights.length > 1) assert.ok(Math.abs(right - Math.max(...rows.map((row) => row.right))) < 2, `edges ${right}`);
    }
    for (let i = 0; i < 40 && (await tiles(page).count()) < 349; i++) {
      await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
      await page.waitForTimeout(80);
    }
    assert.equal(await tiles(page).count(), 349);
    const names = await tiles(page).locator('button:first-child').evaluateAll((all) => all.map((one) => one.id));
    assert.equal(new Set(names).size, 349);
  }
});

test('views, folders and words narrow the list, and the address keeps them', async (t) => {
  const { page } = await open(t);
  await title(page, '오늘, 40장');
  await page.getByRole('button', { name: /^캡션 없음/ }).click();
  await title(page, '캡션 없음, 15장');
  await tiles(page).getByText('캡션이 없습니다').first().waitFor();
  await button(page, '프로필 전체').click();
  await page.getByRole('radio', { name: /demo_minseo, demo_minseo.daily \(데모 민서\)/ }).click();
  await page.getByRole('heading', { name: /^demo_minseo, demo_minseo.daily \(데모 민서\) · 캡션 없음/ }).waitFor();
  await button(page, '전체').click();
  await page.getByPlaceholder('캡션에서 낱말 찾기').fill('RED burgundy');
  await page.waitForURL(/q=RED/);
  await page.reload();
  await page.getByText('burgundy').first().waitFor();
  // Rows that are not drawn yet have a text all the same.
  for (const text of await tiles(page).locator('p').allTextContents()) assert.match(text, /burgundy/);
  await page.getByPlaceholder('캡션에서 낱말 찾기').fill('nothing like this');
  await page.getByText('찾는 사진이 없습니다').waitFor();
});

test('one photo is looked at after another, by keys, and back is back', async (t) => {
  const { page } = await open(t, '?view=today');
  await page.locator('#photo-349').click();
  const viewer = page.getByRole('dialog', { name: '사진 크게 보기' });
  await viewer.getByText('1 / 40').waitFor();
  assert.equal(await button(page, '앞 사진').isDisabled(), true);
  await page.keyboard.press('ArrowRight');
  await viewer.getByText('2 / 40').waitFor();
  assert.match(page.url(), /photo=348/);
  // The words that the new caption has and the present one has not.
  await viewer.locator('mark').first().waitFor();
  const marks = await viewer.locator('mark').allInnerTexts();
  assert.deepEqual(marks.map((text) => text.trim()), ['close-up portrait of a', 'looking down, relaxed pose']);
  assert.equal(await viewer.getByRole('link', { name: '포스트 보기' }).getAttribute('href'), 'https://posts.invalid/348/');
  await page.keyboard.press('Escape');
  await viewer.waitFor({ state: 'detached' });
  assert.ok(!page.url().includes('photo='));
  await page.waitForFunction(() => document.activeElement?.id === 'photo-348');
  // The list goes on while photos are looked through one by one, also when they come slower than the keys.
  await page.route(/photos\?.*cursor/, async (route) => {
    await new Promise((done) => setTimeout(done, 1500));
    await route.continue();
  });
  await page.goto(page.url().replace('view=today', 'view=all'));
  await page.locator('#photo-349').click();
  for (let i = 1; i <= 70; i++) {
    await viewer.getByText(`${i} / 349`, { exact: true }).waitFor();
    await page.keyboard.press('ArrowRight');
  }
  await page.goBack();
  await viewer.waitFor({ state: 'detached' });
});

test('a caption is written by hand, and never over one that changed meanwhile', async (t) => {
  const { page, gallery } = await open(t, '?view=today&photo=347');
  await button(page, '직접 수정').click();
  const area = page.getByRole('textbox', { name: '새로 쓰는 캡션' });
  await area.fill('mine');
  // Another photo and back: what was begun is still there.
  await page.getByRole('button', { name: '다음 사진' }).click();
  await page.waitForURL(/photo=346/);
  await page.getByRole('button', { name: '앞 사진' }).click();
  await page.waitForURL(/photo=347/);
  await button(page, '직접 수정').click();
  assert.equal(await area.inputValue(), 'mine');
  const photo = gallery.photos.find((one) => one.id === 347);
  photo.captions.unshift(gallery.write('of another page', 'owner'));
  await button(page, '저장').click();
  await page.getByText('그사이 캡션이 바뀌었습니다').waitFor();
  assert.equal(await caption(page).innerText(), 'of another page');
  assert.equal(await area.inputValue(), 'mine');
  await button(page, '저장').click();
  await area.waitFor({ state: 'detached' });
  assert.equal(await caption(page).innerText(), 'mine');
  await page.keyboard.press('Escape');
  await tiles(page).getByText('mine', { exact: true }).waitFor();
});

test('what a computer wrote while the owner typed is not replaced unseen', async (t) => {
  const { page, gallery } = await open(t, '?view=today&photo=347');
  await button(page, '다시 쓰기').click();
  await page.getByText('새 캡션을 기다립니다').waitFor();
  await button(page, '직접 수정').click();
  const area = page.getByRole('textbox', { name: '새로 쓰는 캡션' });
  await area.fill('mine');
  const photo = gallery.photos.find((one) => one.id === 347);
  photo.captions.unshift(gallery.write('of a computer', 'model'));
  photo.request = undefined;
  // The page finds it by itself.
  await page.waitForFunction(() => document.querySelector('.gal-caption').textContent === 'of a computer');
  await button(page, '저장').click();
  await page.getByText('그사이 캡션이 바뀌었습니다').waitFor();
  assert.equal(await area.inputValue(), 'mine');
  await button(page, '저장').click();
  await area.waitFor({ state: 'detached' });
  assert.equal(await caption(page).innerText(), 'mine');
});

test('a new caption is asked for, called off, taken, and an earlier one brought back', async (t) => {
  const { page, gallery } = await open(t, '?view=today&photo=348');
  await button(page, '지금 캡션 유지').click();
  await page.getByRole('region', { name: '새 캡션' }).waitFor({ state: 'detached' });
  await button(page, '다시 쓰기').click();
  await page.getByText('새 캡션을 기다립니다').waitFor();
  await button(page, '취소').click();
  await button(page, '다시 쓰기').click();
  await page.getByText('새 캡션을 기다립니다').waitFor();
  // The page finds the answer of the computer by itself.
  const photo = gallery.photos.find((one) => one.id === 348);
  photo.offered = gallery.write('a better one', 'model');
  photo.request = undefined;
  await button(page, '새 캡션으로 바꾸기').click();
  await page.waitForFunction(() => document.querySelector('.gal-caption').textContent === 'a better one');
  await page.getByText(/이전 캡션 \d개/).click();
  const old = page.getByRole('listitem').filter({ hasText: 'an older text of the owner' });
  await old.getByRole('button', { name: '이 캡션 쓰기' }).click();
  await page.waitForFunction(() => document.querySelector('.gal-caption').textContent.startsWith('an older'));
});

test('new photos are told and wait until the owner wants to see them', async (t) => {
  const { page, server, gallery } = await open(t, '?view=today', DESKTOP);
  await title(page, '오늘, 40장');
  await page.clock.install();
  gallery.photos.unshift({ ...gallery.photos[0], id: 350 });
  server.state.progress.today.photos_saved += 1;
  server.push({ kind: 'progress', id: 'job-0' });
  for (let i = 0; i < 12; i++) {
    await page.clock.runFor(4_000);
    await page.waitForTimeout(50);
  }
  assert.equal(await tiles(page).count(), 40);
  await button(page, '새 사진 1장 보기').click();
  await page.locator('#photo-350').waitFor();
  assert.equal(await page.getByText('새 사진 1장 보기').count(), 0);
});

test('new photos are not offered any more once a list shows them', async (t) => {
  const { page, server, gallery } = await open(t, '?view=today', DESKTOP);
  await title(page, '오늘, 40장');
  await page.clock.install();
  gallery.photos.unshift({ ...gallery.photos[0], id: 350 });
  server.state.progress.today.photos_saved += 1;
  server.push({ kind: 'progress', id: 'job-0' });
  for (let i = 0; i < 12; i++) {
    await page.clock.runFor(4_000);
    await page.waitForTimeout(50);
  }
  await button(page, '새 사진 1장 보기').waitFor();
  await page.getByRole('link', { name: '전체', exact: true }).or(button(page, '전체')).first().click();
  await page.locator('#photo-350').waitFor();
  assert.equal(await page.getByText('새 사진 1장 보기').count(), 0);
});

test('photos stay at home, and a photo nobody can draw says so', async (t) => {
  const away = await serve();
  away.state.home = false;
  const page = await browser.newPage();
  t.after(async () => {
    await page.close();
    await away.close();
  });
  await page.goto(`${away.url}/app`);
  await page.getByText('실시간').waitFor();
  await page.waitForTimeout(300);
  await page.getByRole('link', { name: '프로필' }).first().waitFor();
  assert.equal(await page.getByRole('link', { name: '갤러리' }).count(), 0);

  const { page: home } = await open(t, '?view=today&photo=345', DESKTOP, (state) => state.gallery.broken.add(345));
  await home.getByText('이 사진을 보여 줄 수 없습니다').waitFor();
  await home.getByRole('link', { name: '원본 내려받기' }).waitFor();
});

test('the length for training is told while a caption is written', async (t) => {
  const { page } = await open(t, '?view=today&photo=347');
  await button(page, '직접 수정').click();
  const area = page.getByRole('textbox', { name: '새로 쓰는 캡션' });
  await area.fill('a blue wall');
  await page.getByText('글의 길이 3 / 65', { exact: true }).waitFor();
  await area.fill('word '.repeat(70));
  await page.getByText('글의 길이 70 / 65.').waitFor();
  assert.equal(await button(page, '저장').isEnabled(), true);
  await area.fill('파란 벽');
  await page.getByText('셀 수 없습니다').waitFor();
});

test('while the server is away it is said once, and afterwards the photos come by themselves', async (t) => {
  const { page, server } = await open(t);
  await tiles(page).first().waitFor();
  await page.route('**/web/v1/**', (route) => route.abort());
  server.cut();
  await button(page, '최근 7일').click();
  const away = page.getByText('서버에 닿지 않습니다', { exact: true });
  await away.waitFor();
  await page.waitForTimeout(500);
  assert.equal(await away.count(), 1);
  assert.equal(await tiles(page).count(), 0);
  await button(page, '지금 다시 읽기').click();
  // It also asks by itself, so the button may be gone as soon as the server is back.
  await page.unroute('**/web/v1/**');
  await tiles(page).first().waitFor();
  await away.waitFor({ state: 'detached' });
});

test('an edited photo and its original lead to each other, and every post is there', async (t) => {
  const { page } = await open(t, '?view=today&photo=346');
  const viewer = page.getByRole('dialog', { name: '사진 크게 보기' });
  await viewer.getByText('포스트 2개').waitFor();
  assert.equal(await viewer.locator('.gal-posts a').count(), 2);
  await viewer.getByRole('button', { name: '편집한 사진 보기' }).click();
  await page.waitForURL(/photo=345/);
  await viewer.getByRole('button', { name: '편집하기 전 사진 보기' }).click();
  await page.waitForURL(/photo=346/);
});

test('a photo without a caption says why', async (t) => {
  const { page } = await open(t, '?view=today&photo=342');
  await page.getByText('글이 너무 깁니다. 3번 해 보았고').waitFor();
  await page.goto(page.url().replace('photo=342', 'photo=319'));
  await page.getByText('사진에 사람이 보이지 않아').waitFor();
});

test('a long list draws only what is near, and every group ends with a full row', async (t) => {
  for (const [width, height] of [[1440, 900], [1013, 700], [390, 844]]) {
    const { page } = await open(t, '?view=all', { viewport: { width, height } });
    while ((await tiles(page).count()) < 349) {
      await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
      await page.waitForTimeout(60);
    }
    const groups = await page.locator('.gal-rows').evaluateAll((all) =>
      all.map((group) => {
        const inside = group.getBoundingClientRect();
        const tiles = [...group.children].map((tile) => tile.getBoundingClientRect());
        const last = tiles.filter(({ top }) => Math.abs(top - tiles.at(-1).top) < 1);
        return { drawn: group.firstElementChild.checkVisibility({ contentVisibilityAuto: true }), left: inside.right - 6 - last.at(-1).right, few: last.length };
      }),
    );
    assert.ok(groups.length > 3);
    for (const { left } of groups.slice(0, -1)) assert.ok(Math.abs(left) < 2, `${left} left over at ${width}`);
    assert.equal(groups[0].drawn, false);
  }
});

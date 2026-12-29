// Needs the packages of server/web: `npm ci` there.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { until } from '../world/waiting.mjs';

export const title = 'the screens of the server say what is wrong without the database or the archive, and go on by themselves';

const SCREENS = ['progress', 'profiles', 'gallery?view=all', 'cleanup?view=same', 'cleanup?view=similar', 'cleanup?view=trash', 'cleanup?view=nas', 'computers'];
/** Any of these is an answer to why nothing new is seen. */
const SAID = /닿지 않습니다|데이터베이스|저절로 다시|다시 읽기|다시 읽습니다/;

export async function run({ site, app, server, account }) {
  const { chromium } = createRequire(new URL('../../../server/web/package.json', import.meta.url))('playwright');
  site.open(account, [['person'], ['person', 'person']]);
  await app.finish('collect', account);
  const password = readFileSync(join(app.data, '..', 'server', 'private', 'admin'), 'utf8').trim();
  const browser = await chromium.launch();
  try {
    const errors = [];
    const open = async (options, screen) => {
      const context = await browser.newContext({ ...options, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
      const page = await context.newPage();
      page.setDefaultTimeout(30_000);
      page.on('pageerror', (error) => errors.push(error.message));
      await page.goto(`${server.address}/app/${screen}`);
      await page.locator('[name=username]').fill('soak');
      await page.locator('[name=password]').fill(password);
      await page.locator('form button').click();
      // Signing in leads back to what was to be seen.
      await page.waitForURL(`${server.address}/app/${screen}`);
      await page.locator('h1').waitFor();
      return page;
    };
    const phone = await open({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true }, 'gallery?view=all');
    const desk = await open({ viewport: { width: 1280, height: 900 } }, 'cleanup?view=trash');
    const settled = (page) =>
      until('a screen without a complaint', 90, async () => {
        const text = await page.locator('body').innerText();
        return !(await page.locator('.sui-skeleton').count()) && !/닿지 않습니다|다시 읽습니다|다시 읽기/.test(text.replaceAll('모든 사진 다시 읽기', ''));
      });
    const visit = async (page, screen, check) => {
      await page.evaluate((to) => {
        history.pushState(null, '', `/app/${to}`);
        dispatchEvent(new PopStateEvent('popstate'));
      }, screen);
      await page.locator('h1').waitFor();
      await check(page, screen);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, `${screen} is too wide`);
    };
    const everywhere = async (check) => {
      for (const screen of SCREENS) for (const page of [phone, desk]) await visit(page, screen, check);
    };
    await everywhere(settled);

    await server.database.kill();
    await everywhere((page, screen) => until(`${screen} says that the database is away`, 60, async () => SAID.test(await page.locator('body').innerText())));
    await server.database.start();
    await everywhere(settled);

    // Without the archive the lists are there, and nothing is moved.
    await visit(desk, 'gallery?view=all', settled);
    await desk.locator('.gal-tile button').first().click();
    await server.storage.leave();
    try {
      await desk.getByRole('button', { name: '휴지통으로', exact: true }).first().click();
      await desk.getByRole('button', { name: '휴지통으로 옮기기' }).click();
      await until('a word about the archive', 60, async () => /NAS|저장소/.test(await desk.locator('.cln-to-trash').innerText()));
      await everywhere((page) => page.waitForTimeout(500));
    } finally {
      await server.storage.comeBack();
    }
    await everywhere(settled);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
}

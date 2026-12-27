// Pictures of both screens on a phone and a desktop, light and dark, with invented data,
// into out/pictures or the folder given.
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { serve } from '../tests/server.mjs';

const out = process.argv[2] ?? fileURLToPath(new URL('../out/pictures', import.meta.url));
await mkdir(out, { recursive: true });
const server = await serve();
const browser = await chromium.launch();
const devices = {
  phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 },
  desktop: { viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 },
};
for (const colorScheme of ['light', 'dark'])
  for (const [device, options] of Object.entries(devices)) {
    const context = await browser.newContext({ ...options, colorScheme, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
    const page = await context.newPage();
    const shot = async (name) => {
      await page.waitForTimeout(700);
      await page.screenshot({ path: `${out}/${device}-${name}-${colorScheme}.png` });
    };
    await page.goto(`${server.url}/app`);
    await page.getByText('컴퓨터 3대가').waitFor();
    await shot('progress');
    await page.goto(`${server.url}/app/profiles`);
    await page.getByText('프로필 1,000개').waitFor();
    await shot('profiles');
    await page.getByRole('button', { name: /demo_dahye_0008/ }).click();
    await shot('edit');
    await context.close();
  }
await browser.close();
await server.close();

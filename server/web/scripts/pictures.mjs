// Pictures of the screens on a phone and a desktop, light and dark, with invented data,
// into out/pictures or the folder given.
import { still } from '../../../ui/scripts/still.mjs';
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { ComputerDesk } from '../tests/computers.mjs';
import { NasCheck } from '../tests/nas.mjs';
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
    await still(page);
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
    for (const [name, address] of [['gallery', ''], ['photo', '&photo=348']]) {
      await page.goto(`${server.url}/app/gallery?view=today${address}`);
      await page.getByText('chestnut long wavy hair').first().waitFor();
      await shot(name);
    }
    for (const view of ['same', 'similar', 'trash']) {
      await page.goto(`${server.url}/app/cleanup?view=${view}`);
      await page.locator('.cln-picture').first().waitFor();
      await shot(`cleanup-${view}`);
    }
    server.state.nas = new NasCheck();
    await page.goto(`${server.url}/app/cleanup?view=nas`);
    await page.getByText('마지막 결과').waitFor();
    await shot('cleanup-nas');
    server.state.computers = new ComputerDesk();
    server.state.computers.asks({ known: true });
    await page.goto(`${server.url}/app/computers`);
    await page.getByText('043 741').waitFor();
    await shot('computers');
    server.state.computers.facts = { ...server.state.computers.facts, waiting: [], computers: [] };
    await page.getByText('첫 컴퓨터 연결하기').waitFor();
    await shot('computers-first');
    await context.close();
  }
await browser.close();
await server.close();

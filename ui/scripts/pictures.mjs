// Pictures of the gallery, light and dark, at desktop and 390 px width, into out/pictures.
import { still } from './still.mjs';
import { mkdir } from 'node:fs/promises';
import { chromium } from 'playwright';

const gallery = new URL('../out/gallery/index.html', import.meta.url).href;
const out = new URL('../out/pictures/', import.meta.url).pathname;
await mkdir(out, { recursive: true });
const browser = await chromium.launch();
const sizes = { wide: { width: 1600, height: 1000 }, phone: { width: 390, height: 844 } };
for (const [size, viewport] of Object.entries(sizes))
  for (const theme of ['light', 'dark'])
    for (const screen of ['collect', 'profiles', 'progress', 'captions', 'settings']) {
      const page = await browser.newPage({ viewport, deviceScaleFactor: 1 });
      await still(page);
      page.on('pageerror', (error) => {
        throw error;
      });
      await page.goto(`${gallery}?s=${screen}&t=${theme}`);
      await page.evaluate(() => document.fonts.ready);
      await page.waitForTimeout(700);
      // A full page picture would stretch fixed bars, so grow the window instead.
      const height = await page.evaluate(() => document.documentElement.scrollHeight);
      await page.setViewportSize({ ...viewport, height: Math.max(viewport.height, height) });
      await page.screenshot({ path: `${out}${size}-${screen}-${theme}.png` });
      await page.close();
    }
await browser.close();

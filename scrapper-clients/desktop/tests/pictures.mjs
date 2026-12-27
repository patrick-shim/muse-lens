// Pictures of the collect screen in every state, drawn by the real screens from invented data.
// node tests/pictures.mjs <folder> [state ...]
import { mkdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { PAGE, SIGN_IN, scenes } from './fixtures/scenes.mjs';

const out = process.argv[2];
if (!out) throw new Error('Where do the pictures go?');
await mkdir(out, { recursive: true });
const root = fileURLToPath(new URL('../out/', import.meta.url));
const { viewFromState } = await import(`${root}test/engine-view.mjs`);
const { PhotoFeed } = await import(`${root}test/photos.mjs`);
const all = scenes({ viewFromState, PhotoFeed });
const wanted = process.argv.slice(3);
const shots = Object.keys(all).filter((name) => !wanted.length || wanted.includes(name)).map((name) => ({ name, view: name }));
if (!wanted.length)
  shots.push(
    ...['working', 'idle', 'paused', 'resting'].map((view) => ({ name: `${view}-dark`, view, theme: 'dark' })),
    ...[[1280, 860], [1024, 720], [720, 600], [1920, 1200]].flatMap(([width, height]) =>
      ['working', 'idle'].map((view) => ({ name: `${view}-${width}`, view, width, height }))),
    ...['light', 'dark'].flatMap((theme) =>
      [['captions', '캡션'], ['settings', '설정'], ['profiles', '프로필'], ['history', '기록']].map(([name, screen]) => ({ name: theme === 'dark' ? `${name}-dark` : name, view: 'working', theme, screen }))),
  );
const PROFILES = {
  total: 6,
  next_cursor: null,
  profiles: all.idle.engine.choices.filter((c) => c.name).map((c, i) => ({
    id: i + 1, username: c.name, folder: c.folder ?? null, state: i === 4 ? 'paused' : 'on', priority: ['highest', 'high', 'normal'][i] ?? 'normal',
    photos: [1204, 860, 2311, 0, 418, 97][i] ?? 12, version: 1, work: null, last_check: i === 3 ? null : new Date(Date.now() - (i + 1) * 864e5).toISOString(),
  })),
};
const TYPES = { js: 'text/javascript', css: 'text/css', html: 'text/html', woff2: 'font/woff2' };
const browser = await chromium.launch();
const queue = [...shots];
async function worker() {
  for (let shot = queue.shift(); shot; shot = queue.shift()) {
    const { name, view, theme = 'light', width = 1600, height = 1000, screen } = shot;
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: Number(process.env.SCALE ?? 1), colorScheme: theme });
    page.on('pageerror', (error) => console.error(name, error));
    await page.addInitScript(
      (value) => {
        window.scrapper = { platform: 'mac', view: async () => value, command: async () => {}, subscribe: () => () => {}, onScreen: () => () => {}, profiles: async () => ({ status: 200, body: value.fakePage }), viewport: async () => true };
      },
      { ...all[view], settings: { ...all[view].settings, theme }, fakePage: PROFILES },
    );
    await page.route('**/*', async (route) => {
      const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
      const body = await readFile(`${root}ui/${file}`).catch(() => undefined);
      if (!body) return route.fulfill({ status: 404 });
      // The page asks for its own scheme and forbids the rest. Here a plain host stands for it.
      const text = file === 'index.html' ? body.toString().replaceAll('app://scrapper/', '/').replace(/<meta\s+http-equiv[^>]*>/s, '') : body;
      return route.fulfill({ body: text, contentType: TYPES[file.split('.').pop()] });
    });
    await page.goto('http://x.test/');
    if (screen) await page.getByRole('button', { name: screen, exact: true }).click();
    await page.evaluate((html) => {
      const slot = document.querySelector('.browser-slot');
      if (slot) slot.style.position = 'relative', (slot.innerHTML = html);
    }, view === 'login' ? SIGN_IN : PAGE);
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(700);
    await page.screenshot({ path: `${out}/${name}.png` });
    await page.close();
  }
}
await Promise.all(Array.from({ length: 6 }, worker));
await browser.close();

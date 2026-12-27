// Pictures of the collect screen in every state, drawn by the real screens from invented data.
// node tests/pictures.mjs <folder> [state ...]
import { mkdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { object, person } from './fixtures/portraits.mjs';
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
    // The card behind the version, with the words the updater has for it.
    ...['light', 'dark'].flatMap((theme) => ['latest', 'ready'].map((card) => ({ name: `version-${card}-${theme}`, view: 'working', theme, card }))),
    { name: 'version-720', view: 'working', width: 720, height: 600, card: 'latest' },
    { name: 'version-fetching', view: 'idle', card: 'fetching' },
    { name: 'version-settings', view: 'idle', card: 'latest', screen: '설정', press: '버전과 업데이트' },
  );
// Before captions were ever set up here.
const setups = {
  'setup-ready': { state: 'ready', models: ['qwen4:35b-a3b', 'demo-vision:8b'] },
  'setup-no-ollama': { state: 'captions_no_ollama', models: [] },
};
for (const name of Object.keys(setups)) if (!wanted.length || wanted.includes(name)) shots.push(...['light', 'dark'].map((theme) => ({ name: `${name}-${theme}`, view: 'idle', theme, screen: '캡션', setup: setups[name] })));
const { version } = JSON.parse(await readFile(new URL('../../../release.json', import.meta.url), 'utf8'));
const NEXT = '0.00.99';
const UPDATES = {
  latest: { state: 'latest', title: '최신 버전입니다', text: '새 버전이 나오면 컴퓨터를 쓰지 않을 때 저절로 바뀝니다.', now: false },
  fetching: { state: 'fetching', version: NEXT, title: `${NEXT} 버전을 받는 중입니다`, text: '받는 동안에도 하던 일은 계속합니다.', now: false },
  ready: { state: 'ready', version: NEXT, title: `${NEXT} 버전이 나왔습니다`, text: '컴퓨터를 쓰지 않을 때 스스로 바꿉니다. 바뀐 점: 더 빨라짐', now: true },
};
// A computer that writes captions while it collects.
const READING = {
  cpu: 0.34, gpu: 0.93, memory: { used: 41e9, total: 64e9 },
  disk: { ssd: true, free: 712e9, total: 2e12, read: 1.2e6, written: 18.4e6 }, network: { received: 6.3e6, sent: 420e3 },
};
const PROFILES = {
  total: 6,
  next_cursor: null,
  profiles: all.idle.engine.choices.filter((c) => c.name).map((c, i) => ({
    id: i + 1, username: c.name, folder: c.folder ?? null, state: i === 4 ? 'paused' : 'on', priority: ['highest', 'high', 'normal'][i] ?? 'normal',
    photos: [1204, 860, 2311, 0, 418, 97][i] ?? 12, version: 1, work: null, last_check: i === 3 ? null : new Date(Date.now() - (i + 1) * 864e5).toISOString(),
  })),
};
// Photos judged to draw the line by, and the screen where it is drawn.
const judged = Array.from({ length: 160 }, (_, i) => {
  const score = Math.fround(i < 70 ? 0.97 - i * 0.008 : i < 110 ? 0.4 - (i - 69) * 0.0085 : Math.max(0, 0.05 - (i - 110) * 0.001));
  return { src: score >= 0.2 ? person(i) : `${object((i % 3) + 1)}#${i}`, score };
});
const trials = {
  line: { trial: { state: 'ended', all: 160, judged: 158, skipped: 2 } },
  'line-looking': { trial: { state: 'looking', all: 500, judged: 158, skipped: 2 } },
  'line-moved': { trial: { state: 'ended', all: 160, judged: 160, skipped: 0 }, move: 12 },
  'line-begin': { photos: [] },
  'line-away': { trial: { state: 'ended', judged: 0, skipped: 0, why: 'storage_away' }, photos: [] },
};
for (const name of Object.keys(trials)) if (!wanted.length || wanted.includes(name)) shots.push(...['light', 'dark'].map((theme) => ({ name: theme === 'dark' ? `${name}-dark` : name, view: 'idle', theme, screen: '설정', line: trials[name] })));
if (!wanted.length || wanted.includes('line')) shots.push({ name: 'line-720', view: 'idle', screen: '설정', width: 720, height: 600, line: trials.line });
// The band of lamps: later in its round, and where nothing may move.
if (!wanted.length || wanted.includes('ticker'))
  shots.push(
    ...['light', 'dark'].map((theme) => ({ name: `ticker-${theme}`, view: 'working', theme, passed: 30_000 })),
    ...['light', 'dark'].map((theme) => ({ name: `ticker-work-${theme}`, view: 'working', theme, passed: 1 })),
    { name: 'ticker-still', view: 'working', still: true },
    { name: 'ticker-still-720', view: 'working', width: 720, height: 600, still: true },
  );
const TYPES = { js: 'text/javascript', css: 'text/css', html: 'text/html', woff2: 'font/woff2' };
const browser = await chromium.launch();
const queue = [...shots];
async function worker() {
  for (let shot = queue.shift(); shot; shot = queue.shift()) {
    const { name, view, theme = 'light', width = 1600, height = 1000, screen, card, press, line, passed, still, setup } = shot;
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: Number(process.env.SCALE ?? 1), colorScheme: theme, reducedMotion: still ? 'reduce' : 'no-preference' });
    page.on('pageerror', (error) => console.error(name, error));
    await page.addInitScript(
      (value) => {
        window.muselens = { platform: 'mac', view: async () => value, command: async () => {}, subscribe: () => () => {}, onScreen: () => () => {}, onSeen: () => () => {}, onMachine: (tell) => (setTimeout(tell, 50, value.reading), () => {}), profiles: async () => ({ status: 200, body: value.fakePage }), viewport: async () => true, trial: async () => value.judged };
      },
      { ...all[view], ...(setup ? { engine: { ...all[view].engine, captions: undefined, captionSetup: setup } } : {}), settings: { ...all[view].settings, theme }, fakePage: PROFILES, version, serverVersion: version, reading: READING, judged: line?.photos ?? judged, ...(line?.trial ? { trial: line.trial } : {}), update: UPDATES[card ?? 'latest'] },
    );
    await page.route('**/*', async (route) => {
      const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
      const body = await readFile(`${root}ui/${file}`).catch(() => undefined);
      if (!body) return route.fulfill({ status: 404 });
      // The page asks for its own scheme and forbids the rest. Here a plain host stands for it.
      const text = file === 'index.html' ? body.toString().replaceAll('app://muselens/', '/').replace(/<meta\s+http-equiv[^>]*>/s, '') : body;
      return route.fulfill({ body: text, contentType: TYPES[file.split('.').pop()] });
    });
    await page.goto('http://x.test/');
    if (screen) await page.getByRole('button', { name: screen, exact: true }).click();
    if (line) {
      await page.getByRole('button', { name: '기준 자세히 정하기' }).click();
      for (let i = 0; i < (line.move ?? 0); i++) await page.getByRole('slider').press('ArrowRight');
    }
    await page.evaluate((html) => {
      const slot = document.querySelector('.browser-slot');
      if (slot) slot.style.position = 'relative', (slot.innerHTML = html);
    }, view === 'login' ? SIGN_IN : PAGE);
    if (press) await page.getByRole('button', { name: press }).click();
    else if (card) await page.locator('.version').click();
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(700);
    if (passed) await page.locator('.sui-ticker canvas').evaluate((sign, at) => (sign.getAnimations()[0].currentTime = at), passed);
    await page.screenshot({ path: `${out}/${name}.png` });
    await page.close();
  }
}
await Promise.all(Array.from({ length: 6 }, worker));
await browser.close();

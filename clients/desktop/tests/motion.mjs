// What the collect screen costs while photos go through it: node tests/motion.mjs [seconds]
// ONLY names one of the two states, STILL leaves the band out, CSS adds rules, to try what a change saves.
// The share of one core of the screen and of what draws it, from invented data at a real pace.
import { readFile, readdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { person } from './fixtures/portraits.mjs';
import { scenes } from './fixtures/scenes.mjs';

const SECONDS = Number(process.argv[2] ?? 20);
const root = fileURLToPath(new URL('../out/', import.meta.url));
const { viewFromState } = await import(`${root}test/engine-view.mjs`);
const { PhotoFeed } = await import(`${root}test/photos.mjs`);
const all = scenes({ viewFromState, ...(await import(`${root}test/refusal.mjs`)), PhotoFeed });
const TYPES = { js: 'text/javascript', css: 'text/css', html: 'text/html', woff2: 'font/woff2' };
/** The steps of one photo with the time each takes, as measured on a real computer. */
const STEPS = [['download', 700], ['person', 900], ['compare', 1200], ['nas', 900], ['nas', 300, true]];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1728, height: 1080 }, deviceScaleFactor: 2, colorScheme: 'dark' });
await page.addInitScript(() => {
  window.muselens = { platform: 'mac', view: async () => window.now, command: async () => {}, subscribe: (tell) => ((window.tell = tell), () => {}), onScreen: () => () => {}, onSeen: () => () => {}, onMachine: (tell) => { const timer = setInterval(() => tell({ cpu: Math.random(), gpu: Math.random(), network: { received: Math.random() * 1e7, sent: 1e5 } }), 2000); return () => clearInterval(timer); }, profiles: async () => ({ status: 503 }), viewport: async () => true };
});
await page.route('**/*', async (route) => {
  const file = new URL(route.request().url()).pathname.slice(1) || 'index.html';
  const body = await readFile(`${root}ui/${file}`).catch(() => undefined);
  if (!body) return route.fulfill({ status: 404 });
  return route.fulfill({ body: file === 'index.html' ? body.toString().replaceAll('app://muselens/', '/').replace(/<meta\s+http-equiv[^>]*>/s, '') : body, contentType: TYPES[file.split('.').pop()] });
});
const cdp = await browser.newBrowserCDPSession();
const used = async () => {
  const { processInfo } = await cdp.send('SystemInfo.getProcessInfo');
  return Object.fromEntries(['renderer', 'GPU'].map((type) => [type, processInfo.filter((p) => p.type === type).reduce((sum, p) => sum + p.cpuTime, 0)]));
};
for (const name of (process.env.ONLY ?? 'resting working').split(' ')) {
  const view = structuredClone(all[name]);
  view.settings.theme = 'dark';
  view.settings.ticker = !process.env.STILL;
  if (view.run.pause) view.run.pause.until = Date.now() + 9e5;
  await page.addInitScript((value) => { window.now = value; }, view);
  await page.goto('http://x.test/');
  await page.waitForTimeout(3000);
  await page.evaluate(({ steps, pictures, name }) => {
    let n = 0;
    const base = window.now;
    const old = base.engine.photos.flow;
    const go = (flow) => {
      const [stage, time, passed] = steps[n % steps.length];
      const id = `m${Math.floor(n / steps.length)}`;
      n++;
      const photo = { id, src: pictures[Math.floor(n / steps.length) % pictures.length], stage, ...(passed ? { passed } : {}) };
      const next = [photo, ...flow.filter((p) => p.id !== id)].slice(0, 12);
      window.tell(structuredClone({ ...base, engine: { ...base.engine, photos: { ...base.engine.photos, flow: next } } }));
      setTimeout(go, time, next);
    };
    if (name === 'working') go(old);
  }, { steps: STEPS, pictures: Array.from({ length: 8 }, (_, i) => person(i)), name });
  if (process.env.CSS) await page.addStyleTag({ content: process.env.CSS });
  const before = await used();
  await page.waitForTimeout(SECONDS * 1000);
  const after = await used();
  console.log(name, Object.entries(after).map(([type, time]) => `${type} ${(((time - before[type]) / SECONDS) * 100).toFixed(1)}%`).join('  '),
    'endless:', await page.evaluate(() => [...new Set(document.getAnimations().filter((a) => a.effect.getTiming().iterations === Infinity).map((a) => a.animationName))].join() || 'none'));
}
await browser.close();

// The Electron side of tests/hidden.mjs. A made-up profile of 200 posts is scrolled to its
// end through the real browser host, once for each way the window can be out of sight.
import { app, BrowserWindow, session } from 'electron';
import { writeFileSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';

// Electron would open a window for it on the desktop of whoever runs this, and wait there.
let failed = false;
function fail(error, results = []) {
  if (failed) return;
  failed = true;
  writeFileSync(process.env.MUSELENS_HIDDEN_RESULT, JSON.stringify({ results, error: String(error?.stack ?? error) }));
  app.exit(1);
}
process.on('uncaughtException', (error) => fail(error));
process.on('unhandledRejection', (error) => fail(error));

const { BrowserHost } = await import(process.env.MUSELENS_HOST_BUNDLE);
const { putAway } = await import(process.env.MUSELENS_AWAY_BUNDLE);
const POSTS = 200;
const PROFILE = 'https://www.instagram.com/loading_fixture/';
// New posts arrive as the page is scrolled, by timers and frames, which is what a browser
// slows down for a page nobody sees.
const PAGE = `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${PROFILE}">
<style>body{margin:0}a{display:block;height:120px}#end{height:40px}</style><main id="grid"></main><div id="end"></div>
<script>
let count = 0, waiting = false;
function more() {
  if (waiting || count >= ${POSTS}) return;
  waiting = true;
  setTimeout(() => requestAnimationFrame(() => {
    for (let i = 0; i < 12 && count < ${POSTS}; i++) {
      const a = document.createElement('a');
      a.href = '/p/Post' + String(++count).padStart(3, '0') + '/';
      a.textContent = count;
      document.getElementById('grid').append(a);
    }
    waiting = false;
    observer.unobserve(end); observer.observe(end);
  }), 150);
}
const end = document.getElementById('end');
const observer = new IntersectionObserver((entries) => entries[0].isIntersecting && more());
observer.observe(end);
</script>`;
const STEP = `(() => {
  const found = [...document.querySelectorAll('a[href^="/p/"]')].map((a) => a.getAttribute('href'));
  window.scrollBy(0, Math.round(innerHeight * 0.8));
  return JSON.stringify(found);
})()`;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const states = {
  visible: () => {},
  minimized: (window) => window.minimize(),
  covered: (window) => {
    const cover = new BrowserWindow({ ...window.getBounds(), alwaysOnTop: true });
    cover.show();
    return () => cover.destroy();
  },
  // A full-screen window of macOS lives on a desktop of its own and moves there.
  ...(process.platform === 'darwin' && {
    elsewhere: async (window) => {
      const other = new BrowserWindow({ ...window.getBounds() });
      const there = new Promise((done) => other.once('enter-full-screen', done));
      other.setFullScreen(true);
      await Promise.race([there, sleep(10_000)]);
      if (!other.isFullScreen()) throw new Error('the other desktop did not open');
      return async () => {
        const back = new Promise((done) => other.once('leave-full-screen', done));
        other.setFullScreen(false);
        await Promise.race([back, sleep(10_000)]);
        other.destroy();
      };
    },
  }),
  // What closing the window does in the app.
  hidden: (window) => putAway(window),
};

async function collect(name) {
  const isolated = session.fromPartition(`hidden-${name}`, { cache: false });
  await isolated.protocol.handle('https', (request) =>
    request.url === PROFILE
      ? new Response(PAGE, { headers: { 'Content-Type': 'text/html; charset=utf-8' } })
      : new Response('', { status: 404 }),
  );
  const window = new BrowserWindow({ width: 1100, height: 800 });
  const host = new BrowserHost(window, isolated, () => {});
  // As the app does, the host lays its view out again when the window changes.
  for (const event of ['minimize', 'restore', 'hide', 'show', 'resize']) window.on(event, () => host.layout());
  const signal = new AbortController().signal;
  let id = 0;
  const send = (op, args) =>
    host.handle({ v: 1, type: 'request', id: ++id, generation: 1, op, args, timeout: 20 }, signal);
  host.setViewport({ x: 0, y: 0, width: 1000, height: 700, visible: true });
  host.beginInvocation();
  await send('begin', { profile: 'loading_fixture' });
  await send('navigate', { url: PROFILE });
  await sleep(1000);
  const undo = await states[name](window);
  // The work goes on to other pages while the window is away, so a page is opened then too.
  await sleep(2000);
  await send('navigate', { url: PROFILE });
  await sleep(500);
  const away = { minimized: window.isMinimized(), shown: window.isVisible(), covered: name === 'covered' && undo !== undefined };
  const posts = new Set();
  const started = performance.now();
  while (posts.size < POSTS && performance.now() - started < 120_000) {
    for (const post of JSON.parse(await send('evaluate', { script: STEP }))) posts.add(post);
    await sleep(100);
  }
  const milliseconds = Math.round(performance.now() - started);
  await send('close', {});
  await host.endInvocation();
  host.dispose();
  // The window still changes after its page is gone, as when the app closes.
  await sleep(200);
  window.setSize(900, 700);
  host.layout();
  host.setHandsOn(true);
  await undo?.();
  window.destroy();
  return { name, away, posts: [...posts].sort(), milliseconds };
}

// Chromium switches to try on a system where this test fails, separated by commas.
for (const entry of (process.env.MUSELENS_HIDDEN_SWITCHES ?? '').split(',').filter(Boolean)) {
  const [name, ...value] = entry.split('=');
  app.commandLine.appendSwitch(name, value.join('=') || undefined);
}
app.on('window-all-closed', () => {});
// Electron is ready only after this module has run, so nothing here may wait for it at the top.
void (async () => {
  await app.whenReady();
  const results = [];
  try {
    for (const name of Object.keys(states)) results.push(await collect(name));
    await writeFile(process.env.MUSELENS_HIDDEN_RESULT, JSON.stringify({ results }));
    app.exit(0);
  } catch (error) {
    fail(error, results);
  }
})();

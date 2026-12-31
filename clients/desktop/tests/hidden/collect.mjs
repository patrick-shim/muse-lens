// The Electron side of tests/hidden.mjs. A made-up profile of 200 posts is scrolled to its
// end through the real browser host, once for each way the window can be out of sight.
import { app, BrowserWindow, Menu, session } from 'electron';
import { writeFileSync } from 'node:fs';
import { readProbe } from '../../../shared/Browser/read-probe.mjs';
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
const POSTS = 200;
// What the engine asks a post for its photo.
const PROBE = readProbe();
const photoOf = (width, name = 1) => `https://scontent.cdninstagram.com/v/${name}_n.jpg?stp=a,b_p${width}`;
const media = { original_width: 3024, image_versions2: { candidates: [{ url: photoOf(3024), width: 3024, height: 4032 }, { url: photoOf(1080), width: 1080, height: 1440 }] } };
const another = { original_width: 4000, image_versions2: { candidates: [{ url: photoOf(4000, 2), width: 4000, height: 4000 }] } };
/** Where the page has its largest photo: in the list of the image, in the data it came with, or in what the image was drawn from. */
const POSTS_WITH = {
  PhotoInList: [[1440, 320, 640, 1080], ''],
  PhotoInData: [[640, 1080], `<script type="application/json">${JSON.stringify({ require: [[{ items: [another, { carousel_media: [media] }] }]] })}</script>`],
  PhotoDrawn: [[640, 1080], `<script>document.getElementById('photo').__reactFiber$x = { memoizedProps: { alt: '' }, return: { memoizedProps: { other: ${JSON.stringify(another)}, media: ${JSON.stringify(media)} } } }</script>`],
  // The page came with small sizes only, as for the large photos of an older post, but another answer had it.
  PhotoStored: [[640, 1080], `<script type="application/json">${JSON.stringify({ items: [{ ...media, image_versions2: { candidates: media.image_versions2.candidates.slice(1) } }] })}</script>
<script>{ const records = { a: { url: '${photoOf(3024)}', width: 3024, height: 4032 }, b: { url: '${photoOf(4000, 2)}', width: 4000, height: 4000 }, c: null, d: { text: 'x' } };
const environment = { getStore: () => ({ getSource: () => ({ getRecordIDs: () => Object.keys(records), get: (id) => records[id] }) }) };
document.getElementById('photo').__reactFiber$x = { memoizedProps: { alt: '' }, return: { memoizedProps: { value: { environment } } } }; }</script>`],
};
const addressOf = (code) => `https://www.instagram.com/p/${code}/`;
const POST_PAGES = Object.fromEntries(Object.entries(POSTS_WITH).map(([code, [widths, data]]) => [addressOf(code), `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${addressOf(code)}"><style>#photo{width:470px;height:300px}</style>
<main><article><header><a href="/loading_fixture/">loading_fixture</a></header><img id="photo" alt="A photo" sizes="470px" srcset="${widths.map((w) => `${photoOf(w)} ${w}w`).join(', ')}">
<a href="${addressOf(code)}"><time datetime="2026-12-01T00:00:00Z">1</time></a></article></main>${data}`]));
const PROFILE = 'https://www.instagram.com/loading_fixture/';
// New posts arrive as the page is scrolled, by timers and frames, which is what a browser
// slows down for a page nobody sees.
const PAGE = `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${PROFILE}">
<style>body{margin:0}a{display:block;height:120px}#end{height:40px}</style><main id="grid"></main><div id="end"></div>
<img id="photo" style="display:none" sizes="600px" srcset="${[320, 480, 640, 750, 1080, 1440].map((w) => `/w${w} ${w}w`).join()}">
<script>
// What the page knows of the computer, from its very first line on.
window.knows = JSON.stringify({ screen: [screen.width, screen.height], size: [innerWidth, innerHeight], sharp: devicePixelRatio, place: [screenX, screenY], window: [outerWidth, outerHeight],
  hover: matchMedia('(hover: hover)').matches, fine: matchMedia('(pointer: fine)').matches, seen: document.visibilityState });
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
const KNOWS = `JSON.stringify([knows, document.getElementById('photo').currentSrc])`;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const states = {
  visible: () => {},
  minimized: (window) => window.minimize(),
  ...(process.env.MUSELENS_COVERS && { covered: (window) => {
    const cover = new BrowserWindow({ ...window.getBounds(), alwaysOnTop: true, show: false });
    cover.show();
    return () => cover.destroy();
  } }),
  // A full-screen window of macOS lives on a desktop of its own and moves there.
  ...(process.platform === 'darwin' && process.env.MUSELENS_COVERS && {
    elsewhere: async (window) => {
      const other = new BrowserWindow({ ...window.getBounds(), show: false });
      other.show();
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
  hidden: (window) => window.hide(),
  // The window is there, but it shows something else than the page.
  elsewhere_in_the_app: (_window, host) => void host.setViewport({ x: 0, y: 0, width: 1, height: 1, visible: false }),
  // As the app starts by itself after the sign-in to the computer: never seen at all.
  never_shown: () => {},
  // As the app starts otherwise: in the taskbar, but its window never came up.
  started_minimized: () => {},
};

async function collect(name) {
  const isolated = session.fromPartition(`hidden-${name}`, { cache: false });
  await isolated.protocol.handle('https', (request) =>
    request.url === PROFILE || request.url in POST_PAGES
      ? new Response(POST_PAGES[request.url] ?? PAGE, { headers: { 'Content-Type': 'text/html; charset=utf-8' } })
      : request.url.includes('cdninstagram')
        ? new Response(`<svg xmlns="http://www.w3.org/2000/svg" width="${request.url.split('_p')[1]}" height="900"/>`, { headers: { 'Content-Type': 'image/svg+xml' } })
        : new Response('', { status: 404 }),
  );
  const notes = [];
  const window = new BrowserWindow({ width: 1100, height: 800, show: false, enableLargerThanScreen: true, paintWhenInitiallyHidden: true });
  if (!['never_shown', 'started_minimized'].includes(name)) window.show();
  if (name === 'started_minimized') {
    window.minimize();
    // A window manager of Linux moves it over the screen while it goes down.
    await sleep(1000);
  }
  const host = new BrowserHost(window, isolated, () => {}, undefined, undefined, undefined, (message) => notes.push(message));
  // As the app does, the host lays its view out again when the window changes.
  for (const event of ['minimize', 'restore', 'hide', 'show', 'resize']) window.on(event, () => host.layout());
  const signal = new AbortController().signal;
  let id = 0;
  const send = (op, args) =>
    host.handle({ v: 1, type: 'request', id: ++id, generation: 1, op, args, timeout: 20 }, signal);
  host.setViewport({ x: 0, y: 0, width: 1000, height: 700, visible: true });
  // The same page as the owner sees it in the window.
  let inWindow;
  if (name === 'visible') {
    await host.navigate(PROFILE);
    await sleep(500);
    inWindow = await host.contents.executeJavaScript(KNOWS);
  }
  // What a page that was drawn smaller left behind, and what is nobody's business.
  const until = Math.round(Date.now() / 1000) + 9000;
  const left = { url: PROFILE, domain: '.instagram.com', path: '/', secure: true, sameSite: 'lax', expirationDate: until };
  for (const [key, value] of [['dpr', '0.5'], ['wd', '469x420'], ['sessionid', 'secret']]) await isolated.cookies.set({ ...left, name: key, value });
  host.beginInvocation();
  await send('begin', { profile: 'loading_fixture' });
  await send('navigate', { url: PROFILE });
  await sleep(1000);
  const cookies = await isolated.cookies.get({});
  const atWork = await send('evaluate', { script: KNOWS });
  const undo = await states[name](window, host);
  // The work goes on to other pages while the window is away, so a page is opened then too.
  await sleep(2000);
  await send('navigate', { url: PROFILE });
  await sleep(500);
  const away = { minimized: window.isMinimized(), shown: window.isVisible(), covered: name === 'covered' && undo !== undefined };
  const afterwards = await send('evaluate', { script: KNOWS });
  const posts = new Set();
  const started = performance.now();
  while (posts.size < POSTS && performance.now() - started < 120_000) {
    for (const post of JSON.parse(await send('evaluate', { script: STEP }))) posts.add(post);
    await sleep(100);
  }
  const milliseconds = Math.round(performance.now() - started);
  // The owner only watches: the page is smaller and has room for its menu and bar beside its place.
  const watched = [];
  if (name === 'visible') {
    host.setHandsOn(false);
    // The last three are one place: whole, scrolled up in the app, and almost covered.
    for (const [x, y, width, height, whole = height] of [[100, 100, 469, 420], [101, 101, 469, 421], [33, 7, 999, 701], [0, 0, 260, 354], [100, 100, 469, 420], [100, 0, 469, 160, 420], [100, 0, 469, 1, 420]]) {
      // A window on a small screen has no room for all of them.
      if (!host.setViewport({ x, y, width, height, visible: true, whole })) continue;
      await sleep(300);
      const zoom = host.contents.getZoomFactor();
      const [inner, tall, page] = JSON.parse(await send('evaluate', { script: 'JSON.stringify([innerWidth, innerHeight, document.documentElement.clientWidth])' }));
      watched.push({ width, height: whole, zoom, inner, tall, page });
    }
    host.setHandsOn(true);
    host.setViewport({ x: 0, y: 0, width: 1000, height: 700, visible: true });
    await sleep(300);
  }
  // The largest photo is taken, whatever size the page shows it in.
  const photos = [];
  if (name === 'visible')
    for (const [hands, width, code] of [[true, 1000, 'PhotoInList'], [false, 469, 'PhotoInList'], [false, 300, 'PhotoInList'], [false, 469, 'PhotoInData'], [false, 469, 'PhotoDrawn'], [false, 469, 'PhotoStored']]) {
      host.setHandsOn(hands);
      host.setViewport({ x: 0, y: 0, width, height: 700, visible: true });
      await send('navigate', { url: addressOf(code) });
      await sleep(700);
      const told = JSON.parse(await send('evaluate', { script: `${PROBE}\nwindow.InstagramProbe.transportMedia('${code}', 'loading_fixture', false, null, true);` }));
      photos.push({ code, told, shown: await send('evaluate', { script: "document.getElementById('photo').currentSrc" }) });
    }
  host.setHandsOn(true);
  host.setViewport({ x: 0, y: 0, width: 1000, height: 700, visible: true });
  // A page whose program ended opens again as the same one.
  let again;
  if (name === 'visible') {
    host.contents.forcefullyCrashRenderer();
    await sleep(500);
    await send('navigate', { url: PROFILE });
    await sleep(500);
    again = await send('evaluate', { script: KNOWS });
  }
  await send('close', {});
  await host.endInvocation();
  // The owner signs in by hand: the page then lies in the window, and takes words of every language.
  let written;
  if (name === 'visible') {
    host.setHandsOn(true);
    await sleep(1500);
    const inside = window.contentView.children.some((view) => view.webContents === host.contents);
    const field = "document.body.prepend(Object.assign(document.createElement('input'), { id: 'name' })); document.getElementById('name').focus()";
    host.contents.focus();
    await host.contents.executeJavaScript(field);
    await host.contents.insertText('한글 kim');
    for (const type of ['keyDown', 'char', 'keyUp']) host.contents.sendInputEvent({ type, keyCode: '1' });
    await sleep(200);
    written = { inside, text: await host.contents.executeJavaScript("document.getElementById('name').value"), knows: await host.contents.executeJavaScript(KNOWS) };
  }
  host.dispose();
  // The window still changes after its page is gone, as when the app closes.
  await sleep(200);
  window.setSize(900, 700);
  host.layout();
  host.setHandsOn(true);
  await undo?.();
  window.destroy();
  return { name, away, notes, cookies, posts: [...posts].sort(), milliseconds, written, watched, photos, knows: { inWindow, atWork, afterwards, again } };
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
  // The app has no bar inside its window.
  Menu.setApplicationMenu(null);
  const results = [];
  try {
    for (const name of Object.keys(states)) results.push(await collect(name));
    await writeFile(process.env.MUSELENS_HIDDEN_RESULT, JSON.stringify({ results }));
    app.exit(0);
  } catch (error) {
    fail(error, results);
  }
})();

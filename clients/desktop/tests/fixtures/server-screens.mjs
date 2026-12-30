// Runs inside Electron: see tests/server-screens.test.mjs.
import { app, BrowserWindow, shell } from 'electron';
import assert from 'node:assert/strict';
import { createServer } from 'node:https';
import { ServerScreens } from '../../out/test/server-screens.mjs';
import { selfSigned } from './self-signed.mjs';

const until = async (what, look) => {
  for (const end = Date.now() + 15_000; Date.now() < end; await new Promise((done) => setTimeout(done, 50))) {
    const found = await look();
    if (found) return found;
  }
  throw new Error(`Not reached: ${what}`);
};
const heard = [];
function serve(keys, port = 0) {
  const server = createServer({ cert: keys.cert, key: keys.key, minVersion: 'TLSv1.3' }, (request, response) => {
    heard.push(request.url);
    if (request.url === '/app/away') return response.writeHead(303, { location: 'https://photos.example.com/' }).end();
    response.setHeader('set-cookie', 'here=1; Secure; HttpOnly; Path=/; Max-Age=900');
    response.setHeader('content-type', 'text/html').end(`<title>Another name</title><p>${request.headers.cookie ?? 'nobody'}</p>`);
  });
  return new Promise((done) => server.listen(port, '127.0.0.1', () => done(server)));
}
const close = (server) => new Promise((done) => {
  server.close(done);
  server.closeAllConnections();
});

const notes = [];
const opened = [];
shell.openExternal = async (url) => void opened.push(url);

async function run() {
  await app.whenReady();
  const [own, other] = [selfSigned(), selfSigned()];
  let server = await serve(own);
  const { port } = server.address();
  const address = `https://127.0.0.1:${port}`;
  const good = (key) => ({ status: 200, body: { address, key } });
  let answer = { status: 0, body: null };
  let asked = 0;
  // The screen of the tests on Linux minimizes nothing, so there a window is put away as on macOS.
  const platform = process.platform === 'linux' ? 'darwin' : process.platform;
  const screens = new ServerScreens({ platform, minutes: () => 3, putAway: (why) => away.push(why), noted: (code) => notes.push(code), ask: async () => (asked++, answer) }, 300);
  const away = [];
  const windows = () => BrowserWindow.getAllWindows();
  const page = () => windows()[0].webContents;
  const text = () => page().executeJavaScript('document.body?.innerText ?? ""').catch(() => '');
  const shows = (words) => until(words, async () => (await text()).includes(words));
  const at = (path) => until(path, () => page().getURL() === `${address}${path}` && !page().isLoading());

  assert.deepEqual(await screens.open('progress'), answer, 'without a server there is no window');
  assert.equal(windows().length, 0);
  assert.deepEqual([screens.inUse, screens.state], [false, { open: false }]);

  // An earlier server cannot encrypt, so the browser shows it as before.
  answer = { status: 200, body: { address: 'http://192.168.0.10:8081', key: null } };
  assert.equal(await screens.open('gallery'), undefined);
  assert.deepEqual([opened.splice(0), windows().length], [['http://192.168.0.10:8081/app/gallery'], 0]);

  answer = good(own.hash);
  asked = 0;
  await Promise.all([screens.open('progress'), screens.open('progress')]);
  assert.equal(asked, 1, 'pressed twice it opens once');
  await at('/app/progress');
  assert.equal(windows().length, 1);
  assert.ok(windows()[0].isVisible() && screens.inUse && screens.has(page()));
  assert.equal(windows()[0].getTitle(), 'MuseLens 서버');

  // Nothing of the app or of this computer is there.
  assert.equal(await page().executeJavaScript('[typeof require, typeof process, typeof muselens, ...Object.keys(window).filter((name) => /electron|muse/i.test(name))].join()'), 'undefined,undefined,undefined');
  // No other place is reached: not by a page, not by a request, not in another window.
  const reach = (what) => page().executeJavaScript(what, true);
  assert.equal(await reach("fetch('https://photos.example.com/', { mode: 'no-cors' }).then(() => 'there', () => 'nowhere')"), 'nowhere');
  await reach("void (location.href = 'https://photos.example.com/')");
  await reach("open('https://photos.example.com/'); open('https://www.instagram.com/p/fixture/'); 0");
  await reach("void (location.href = '/app/away')");
  await until('the redirect', () => heard.includes('/app/away'));
  await new Promise((done) => setTimeout(done, 300));
  assert.equal(page().getURL(), `${address}/app/progress`);
  assert.equal(windows().length, 1);
  assert.deepEqual(opened.splice(0), ['https://www.instagram.com/p/fixture/'], 'a post opens in the browser');

  // The same screen stays as the owner left it, and another one is opened in the same window.
  const before = heard.length;
  await screens.open('progress');
  assert.equal(heard.length, before);
  await screens.open('gallery');
  await at('/app/gallery');
  await shows('here=1');
  assert.equal(windows().length, 1);

  // The command that puts the app away takes this window along, and tells of it only then.
  const { open, seconds_left: left } = screens.state;
  assert.ok(open && left > 0 && left <= 180, String(left));
  screens.putAway('command');
  await until('no window in the way', () => !screens.state.open);
  assert.deepEqual([screens.state, screens.inUse, away], [{ open: false }, false, ['command']]);
  screens.putAway('command');
  assert.equal(away.length, 1);
  await screens.open('gallery');
  await until('the window again', () => screens.state.open);

  // The server goes away while the owner opens a page, and comes back with another key.
  await close(server);
  answer = { status: 0, body: null };
  await reach("void (location.href = '/app/cleanup?view=trash')");
  await shows('다시 연결하는 중');
  server = await serve(other, port);
  const strangers = heard.length;
  answer = good(own.hash);
  await until('another try', () => (asked = 0, new Promise((done) => setTimeout(() => done(asked > 0), 1_000))));
  await shows('다시 연결하는 중');
  assert.equal(heard.length, strangers, 'somebody with another key hears nothing');
  answer = good(other.hash);
  await at('/app/cleanup?view=trash');
  assert.deepEqual(notes, ['server_screen_away', 'server_screen_back']);
  assert.equal(page().navigationHistory.canGoBack(), false);
  assert.ok(windows().length === 1 && windows()[0].isVisible());
  await shows('nobody');

  // An update of the server fails, and the version before it is back. Then the browser shows it.
  await close(server);
  answer = { status: 200, body: { address: 'http://192.168.0.10:8081', key: null } };
  await reach("void (location.href = '/app/gallery')");
  await shows('이전 버전으로 돌아가');
  assert.deepEqual(opened, [], 'no browser opens by itself');
  await screens.open('gallery');
  assert.deepEqual([opened.splice(0), windows().length], [['http://192.168.0.10:8081/app/gallery'], 0]);

  // And the key that this one had is refused from then on.
  server = await serve(own, port);
  answer = good(other.hash);
  const now = heard.length;
  await screens.open('settings');
  await shows('다시 연결하는 중');
  assert.equal(heard.length, now);

  // A certificate that no authority made is no good where nobody vouched for a key.
  answer = good(null);
  await screens.open('settings');
  await shows('다시 연결하는 중');
  assert.equal(heard.length, now);

  windows()[0].close();
  await until('the end of the window', () => windows().length === 0);
  assert.equal(screens.inUse, false);
  answer = good(own.hash);
  await screens.open('computers');
  await at('/app/computers');
  // The owner is still signed in there.
  await shows('here=1');
  screens.close();
  assert.equal(windows().length, 0);
  await close(server);
}
app.on('window-all-closed', () => {});
run().then(
  () => (console.log('all of it held'), app.exit(0)),
  (error) => (console.error(error), app.exit(1)),
);

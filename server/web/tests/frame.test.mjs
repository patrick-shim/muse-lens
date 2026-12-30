// What stands around every screen, in a real browser against the stand-in server, from the
// committed dist/: signing out, the search that leads everywhere, and the steps back and forward.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, path, state = {}, device = { viewport: { width: 1440, height: 900 } }) {
  const server = await serve();
  Object.assign(server.state, state);
  const page = await browser.newPage({ ...device, locale: 'ko-KR' });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(async () => {
    await page.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(server.url + path);
  await page.getByText('실시간').waitFor();
  return { page, server, button: (name) => page.getByRole('button', { name, exact: true }) };
}

test('signing out works also after signing in again in another tab', async (t) => {
  const { page, server, button } = await open(t, '/app/computers');
  // This one keeps the first token for its changes.
  server.state.computers.asks();
  await button('수락').click();
  await page.getByText('043 741').waitFor({ state: 'detached' });
  server.state.csrf = 'another-token';
  await button('로그아웃').click();
  await page.waitForURL('**/login');
  assert.equal(server.state.signedIn, false);
});

test('a session that is over already leads to signing in as well', async (t) => {
  const { page, server, button } = await open(t, '/app');
  server.state.signedIn = false;
  await button('로그아웃').click();
  await page.waitForURL('**/login');
});

test('whoever could not be signed out is told so and stays', async (t) => {
  for (const device of [undefined, { viewport: { width: 390, height: 844 } }]) {
    const { page, server, button } = await open(t, '/app', {}, device);
    server.state.down = true;
    if (device) await button('더 보기').click();
    await button('로그아웃').filter({ visible: true }).click();
    await page.getByText('아직 로그인되어 있습니다').waitFor();
    assert.equal(new URL(page.url()).pathname, '/app');
    server.state.down = false;
    if (device) await button('더 보기').click();
    await button('로그아웃').filter({ visible: true }).click();
    await page.waitForURL('**/login');
  }
});

test('the search never opens a profile that an earlier word found', async (t) => {
  const { page } = await open(t, '/app');
  await page.keyboard.press('/');
  const dialog = page.getByRole('dialog', { name: '이동' });
  const field = dialog.getByRole('searchbox').or(dialog.getByRole('textbox'));
  await field.fill('demo_haru');
  await dialog.getByRole('link', { name: /demo_haru_0001/ }).waitFor();
  // The answer to these words takes its time, and the key is faster.
  let answer;
  await page.route('**/web/v1/profiles?q=*', async (route) => (await new Promise((resolve) => (answer = resolve)), route.continue()));
  await field.fill('@demo_minseo_0002');
  await page.keyboard.press('Enter');
  assert.equal(await dialog.getByRole('link').count(), 0);
  assert.equal(new URL(page.url()).pathname, '/app');
  await page.waitForTimeout(400);
  answer();
  await dialog.getByRole('link', { name: /demo_minseo_0002/ }).waitFor();
  await page.keyboard.press('Enter');
  await page.waitForURL('**/app/profiles?profile=demo_minseo_0002');
});

test('a page that was opened anew has nothing to go forward to', async (t) => {
  const { page, server, button } = await open(t, '/app');
  await page.getByRole('navigation', { name: '메뉴' }).first().getByRole('link', { name: '프로필' }).click();
  await button('뒤로').click();
  assert.equal(await button('앞으로').isEnabled(), true);
  // A reload keeps the steps.
  await page.reload();
  await page.getByText('실시간').waitFor();
  assert.equal(await button('앞으로').isEnabled(), true);
  await page.goto(`${server.url}/login`);
  await page.goto(`${server.url}/app`);
  await page.getByText('실시간').waitFor();
  assert.equal(await button('앞으로').isEnabled(), false);
  assert.equal(await button('뒤로').isEnabled(), false);
});

test('an address that is not at home never asks for what is only there', async (t) => {
  const asked = [];
  const page = await browser.newPage({ locale: 'ko-KR' });
  await page.clock.install();
  const server = await serve();
  t.after(async () => (await page.close(), server.close()));
  server.state.home = false;
  page.on('request', (request) => asked.push(new URL(request.url()).pathname));
  await page.goto(`${server.url}/app`);
  await page.getByText('실시간').waitFor();
  const progress = () => asked.filter((path) => path === '/web/v1/progress').length;
  const before = progress();
  await page.clock.runFor(130_000);
  assert.ok(progress() > before, 'the page reads on');
  assert.equal(asked.filter((path) => path === '/web/v1/computers').length, 0);
});

test('a stream that is open again stays open, whatever was still asked about the last one', async (t) => {
  const { page, server } = await open(t, '/app');
  let streams = 0;
  page.on('request', (request) => (streams += request.url().endsWith('/web/v1/events')));
  const answers = [];
  await page.route('**/web/v1/session', async (route) => (await new Promise((resolve) => answers.push(resolve)), route.continue()));
  server.cut();
  await page.getByText('다시 연결 중').waitFor();
  await page.evaluate(() => dispatchEvent(new Event('online')));
  await page.getByText('실시간').waitFor();
  assert.equal(streams, 1);
  for (const answer of answers) answer();
  await page.waitForTimeout(2_500);
  assert.equal(streams, 1);
});

test('a computer that asks is told of as soon as the server says that this is home', async (t) => {
  const server = await serve();
  const page = await browser.newPage({ locale: 'ko-KR' });
  t.after(async () => (await page.close(), server.close()));
  server.state.computers.asks();
  const at = {};
  page.on('requestfinished', (request) => (at[new URL(request.url()).pathname] ??= request.timing().startTime));
  await page.goto(`${server.url}/app`);
  await page.getByText('새 컴퓨터가 연결을 기다립니다: 거실 Mac').waitFor();
  const waited = at['/web/v1/computers'] - at['/web/v1/session'];
  assert.ok(waited < 1_000, `${waited} ms`);
});

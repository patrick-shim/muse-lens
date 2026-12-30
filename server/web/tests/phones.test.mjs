// The notifications in a real browser. Only the service of the browser's maker is a stand-in.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
let browser;
// The small browser without a window says no to every notification.
before(async () => (browser = await chromium.launch({ channel: 'chromium' })));
after(() => browser.close());

/** `endpoint`: what the maker's service would give. */
const service = (endpoint) => {
  let subscription = null;
  PushManager.prototype.getSubscription = async () => subscription;
  PushManager.prototype.subscribe = async ({ userVisibleOnly, applicationServerKey }) => {
    if (!userVisibleOnly || applicationServerKey.length !== 65) throw new Error('A browser would refuse this.');
    return (subscription = {
      endpoint,
      options: { applicationServerKey: applicationServerKey.buffer },
      toJSON: () => ({ endpoint, keys: { p256dh: 'public', auth: 'secret' } }),
      unsubscribe: async () => ((subscription = null), true),
    });
  };
};

async function open(t, { allowed = true, before: prepare, userAgent, offered = true } = {}) {
  const server = await serve({ profiles: 1000 });
  const context = await browser.newContext({ ...PHONE, ...(userAgent && { userAgent }), locale: 'ko-KR' });
  context.setDefaultTimeout(10_000);
  if (allowed) await context.grantPermissions(['notifications'], { origin: server.url });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
  t.after(async () => {
    await context.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.addInitScript(service, 'https://push.invalid/one');
  if (prepare) await page.addInitScript(prepare);
  await page.goto(`${server.url}/app/progress`);
  if (offered) await page.getByRole('heading', { name: '휴대폰 알림' }).waitFor();
  return { page, server, context };
}

test('the window of the app is no phone', async (t) => {
  const userAgent = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Electron/45.2.1 Safari/537.36';
  const { page } = await open(t, { userAgent, offered: false });
  await page.getByRole('heading').first().waitFor();
  await page.waitForLoadState('networkidle');
  assert.equal(await page.getByRole('heading', { name: '휴대폰 알림' }).count(), 0);
});

test('a phone is added, tried and removed', async (t) => {
  const { page, server } = await open(t);
  await page.getByRole('button', { name: '이 기기로 알림 받기' }).click();
  await page.getByText('이 기기로 알려 드립니다').waitFor();
  await page.getByText('(이 기기)').waitFor();
  assert.equal(await page.getByRole('button', { name: '이 기기로 알림 받기' }).count(), 0);
  await page.getByRole('button', { name: '시험' }).click();
  await page.getByText('마지막 알림 방금').waitFor();
  await page.getByRole('button', { name: '끄기' }).click();
  await page.getByRole('button', { name: '이 기기로 알림 받기' }).waitFor();
  assert.deepEqual(server.state.phones.phones, []);
  const [{ endpoint, p256dh, auth }] = server.state.changes;
  assert.deepEqual({ endpoint, p256dh, auth }, { endpoint: 'https://push.invalid/one', p256dh: 'public', auth: 'secret' });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
});

test('an iPhone is told to put the page on its home screen first', async (t) => {
  const userAgent = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Version/18.0 Mobile/15E148 Safari/604.1';
  const { page } = await open(t, { userAgent, before: () => delete window.PushManager });
  await page.getByText('먼저 홈 화면에 추가해야 합니다').waitFor();
  assert.equal(await page.getByRole('button', { name: '이 기기로 알림 받기' }).count(), 0);
});

test('without encryption nobody is told to turn it on, but a phone that is there can be removed', async (t) => {
  const { page, server } = await open(t, { offered: false, before: () => Object.defineProperty(window, 'isSecureContext', { value: false }) });
  await page.getByRole('heading').first().waitFor();
  await page.waitForLoadState('networkidle');
  assert.equal(await page.getByText('휴대폰 알림').count(), 0);
  server.state.phones.phones = [{ id: '00000000-0000-4000-8000-000000000001', name: 'iPhone', added_at: '2027-01-01T00:00:00Z', failed: false }];
  await page.reload();
  await page.getByRole('button', { name: '끄기' }).waitFor();
});

test('the program shows what the server sends, and something when it cannot read it', async (t) => {
  const { page, server, context } = await open(t);
  await page.getByRole('button', { name: '이 기기로 알림 받기' }).click();
  await page.getByText('이 기기로 알려 드립니다').waitFor();
  const devtools = await context.newCDPSession(page);
  const registered = new Promise((done) =>
    devtools.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => registrations[0] && done(registrations[0].registrationId)),
  );
  await devtools.send('ServiceWorker.enable');
  const registrationId = await registered;
  const shown = async (data) => {
    for (let tries = 0; tries < 200; tries += 1) {
      // On a busy machine a message right after the program was added gets lost on its way to it.
      if (tries % 20 === 0) await devtools.send('ServiceWorker.deliverPushMessage', { origin: server.url, registrationId, data });
      const all = await page.evaluate(async () => {
        const registration = await navigator.serviceWorker.getRegistration('/app/');
        const notifications = await registration.getNotifications();
        return notifications.map(({ title, body, tag, icon }) => ({ title, body, tag, icon: new URL(icon).pathname }));
      });
      if (all.length) return all;
      await page.waitForTimeout(100);
    }
    return [];
  };
  const [first] = await shown(JSON.stringify({ tag: 'archive', title: 'NAS에 닿지 않습니다', body: 'NAS를 확인해 주세요.' }));
  assert.deepEqual([first.tag, first.title, first.body], ['archive', 'NAS에 닿지 않습니다', 'NAS를 확인해 주세요.']);
  assert.equal((await fetch(server.url + first.icon)).status, 200);
  const both = await shown('not json');
  assert.ok(both.length >= 1);
});

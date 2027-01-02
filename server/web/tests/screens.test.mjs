// The screens in a real browser against the stand-in server. They test the committed dist/,
// so run `npm run build` after changing a source.
import assert from 'node:assert/strict';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { execFile } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { chromium } from 'playwright';
import { serve } from './server.mjs';

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const DESKTOP = { viewport: { width: 1600, height: 1000 } };
let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, path, device = PHONE, state = {}) {
  const server = await serve();
  Object.assign(server.state, state);
  const context = await browser.newContext({ ...device, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
  context.setDefaultTimeout(10_000);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    // A refused request is what some tests are about. A broken policy is not.
    if (message.type() === 'error' && !message.text().startsWith('Failed to load resource'))
      errors.push(message.text());
  });
  t.after(async () => {
    await context.close();
    await server.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(`${server.url}${path}`);
  await page.locator('h1').waitFor();
  return { page, server };
}

const rows = (page) => page.getByRole('list', { name: '프로필' }).getByRole('listitem');
const sideways = (page) =>
  page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
const koreanWords = (page) =>
  page.evaluate(() => {
    const words = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const found = [];
    while (words.nextNode()) if (/[가-힣]/.test(words.currentNode.data) && words.currentNode.parentElement.checkVisibility()) found.push(words.currentNode.data);
    // Names that somebody gave are in any language.
    return found.filter((text) => !/데모|거실|작업|서재|복사본|정리 전|한국어/.test(text));
  });
const smallTargets = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('button, input, a')]
      .filter((e) => !e.closest('.sui-sr'))
      .map((e) => [e, (e.closest('.sui-input') ?? e).getBoundingClientRect()])
      .filter(([, box]) => box.width && (box.width < 43.5 || box.height < 43.5))
      .map(([e, box]) => `${e.ariaLabel ?? e.textContent} ${box.width}x${box.height}`),
  );

/** Every place of the menu, and words that are there once it was read, in both languages. */
const PLACES = [
  ['', '작업 PC', '작업 PC'],
  ['/gallery?view=today', 'chestnut long', 'chestnut long'],
  ['/cleanup?view=same', '남길 사진', 'Stays'],
  ['/cleanup?view=similar', '가장 큼', 'Largest'],
  ['/cleanup?view=trash', '되돌리기', 'Put back'],
  ['/cleanup?view=nas', '미리 보기', 'Preview'],
  ['/profiles', '프로필 1,000개', '1,000 profiles'],
  ['/collections?view=now', 'demo_haru_0001', 'demo_haru_0001'],
  ['/collections?view=history', 'demo_', 'demo_'],
  ['/computers', '거실 Mac', 'Mac'],
  ['/server?view=health', '서버 0.00.12', 'Server 0.00.12'],
  ['/server?view=storage', '새 사진을 여기에 저장', 'Save new photos here'],
  ['/server?view=changes', '수집을 시작함', 'A collection was started'],
  ['/settings?view=collecting', '받을 사진', 'Photos to save'],
  ['/settings?view=range', '받을 포스트', 'Posts to collect'],
  ['/settings?view=captions', '캡션이 없는 사진', 'Photos without a caption'],
  ['/settings?view=apps', '화면과 창', 'Look and window'],
  ['/settings?view=nas', 'NAS', 'NAS'],
  ['/settings?view=notifications', '알림', 'Notifications'],
  ['/settings?view=logs', '로그', 'Logs'],
  ['/settings?view=security', '새 비밀번호', 'New password'],
];
const SIZES = { narrow: { ...PHONE, viewport: { width: 320, height: 700 } }, phone: PHONE, tablet: { ...PHONE, viewport: { width: 820, height: 1180 } }, desktop: DESKTOP };
for (const [name, device] of Object.entries(SIZES))
  for (const language of ['ko', 'en'])
    test(`every screen fits: ${name}, ${language}`, async (t) => {
      const { page, server } = await open(t, '/app', device, { language });
      for (const [address, korean, english] of PLACES) {
        await page.goto(`${server.url}/app${address}`);
        await page.locator('main, #screen').getByText(language === 'ko' ? korean : english).filter({ visible: true }).first().waitFor();
        assert.equal(await sideways(page), 0, address);
        if (device !== DESKTOP) assert.deepEqual(await smallTargets(page), [], address);
        // A phrase without its Korean, or one that never became a phrase.
        if (language === 'en') assert.deepEqual(await koreanWords(page), [], address);
      }
    });

test('every screen fits before its font is there, also with a wider one', async (t) => {
  for (const language of ['ko', 'en']) {
    const { page, server } = await open(t, '/app', SIZES.narrow, { language });
    await page.route('**/*.woff2', (route) => route.abort());
    await page.addInitScript(() =>
      document.addEventListener('DOMContentLoaded', () => {
        const wide = new CSSStyleSheet();
        wide.replaceSync('* { font-family: "DejaVu Sans", Verdana, sans-serif !important; }');
        document.adoptedStyleSheets = [wide];
      }),
    );
    for (const [address, korean, english] of PLACES) {
      await page.goto(`${server.url}/app${address}`);
      await page.locator('main, #screen').getByText(language === 'ko' ? korean : english).filter({ visible: true }).first().waitFor();
      assert.equal(await sideways(page), 0, address);
    }
  }
});

test('a collection that was one visit says how many posts it left', async (t) => {
  for (const [language, words] of [['ko', '남은 120개는 다음 차례에 받습니다.'], ['en', '120 posts are left for the next turn.']]) {
    const { page } = await open(t, '/app/collections?view=history', PHONE, { language });
    await page.getByRole('listitem').filter({ hasText: words }).first().waitFor();
    assert.equal(await page.getByText(words).count(), 1);
  }
});

test('the menu, the way back and the search lead everywhere', async (t) => {
  const { page } = await open(t, '/app', DESKTOP);
  const menu = page.getByRole('navigation', { name: '메뉴' }).first();
  const button = (name) => page.getByRole('button', { name, exact: true });
  await menu.getByRole('link', { name: '프로필' }).click();
  await page.waitForURL('**/app/profiles');
  await menu.getByRole('link', { name: '프로필', exact: true }).and(page.locator('[aria-current="page"]')).waitFor();
  await page.waitForFunction(() => document.title.startsWith('프로필 · '));
  await menu.getByRole('link', { name: '서버' }).click();
  await page.getByRole('link', { name: '저장 공간' }).click();
  await page.waitForURL('**/app/server?view=storage');
  await button('뒤로').click();
  await button('뒤로').click();
  await page.waitForURL('**/app/profiles');
  await button('앞으로').click();
  await page.waitForURL('**/app/server');
  // Without a mouse, from anywhere.
  await page.keyboard.press('/');
  await page.getByRole('dialog', { name: '이동' }).waitFor();
  await page.keyboard.type('휴지통');
  await page.getByRole('dialog').getByRole('link', { name: /휴지통/ }).first().waitFor();
  await page.keyboard.press('Enter');
  await page.waitForURL('**/app/cleanup?view=trash');
});

test('an address that is not at home says why a screen stays closed', async (t) => {
  const { page } = await open(t, '/app/settings?view=apps', DESKTOP, { home: false });
  // What opens there is shown instead.
  await page.getByRole('link', { name: '알림' }).waitFor();
  assert.equal(await page.getByRole('link', { name: '화면과 창' }).count(), 0);
  await page.goto(page.url().replace(/settings.*/, 'gallery'));
  await page.getByText('이 화면은 집에서만 열립니다').waitFor();
});

test('progress says what runs where, what waits and why, and what happened today', async (t) => {
  const { page } = await open(t, '/app');
  await page.getByText('컴퓨터 3대가 수집하고 있습니다.').waitFor();
  const queue = page.getByRole('list', { name: '기다림' }).getByRole('listitem');
  assert.equal(await queue.count(), 8, 'a long queue leaves the rest in sight');
  await page.getByRole('button', { name: '42개 더 보기' }).click();
  assert.equal(await queue.count(), 50);
  const text = await page.locator('main').innerText();
  for (const words of [
    '거실 Mac',
    '40 / 212',
    '포스트를 살펴보는 중',
    '인스타그램 로그인이 필요합니다',
    '인스타그램이 요청을 잠시 막았습니다',
    '요청 제한,',
    '차례 기다림',
    '그 밖에 947개가 더 있습니다.',
    '1,349',
    'DB 인증서를 새로 바꿔야 합니다',
    '사진을 저장하지 못했습니다',
  ])
    assert.ok(text.includes(words), words);
  assert.ok(!/rate_limited|waiting_for_computer|signed_out/.test(text), 'no raw code');
});

test('a computer that waits for the pace says why and when it goes on', async (t) => {
  const { page, server } = await open(t, '/app');
  await page.getByText('40 / 212').waitFor();
  const [mac, pc, laptop] = server.state.progress.computers;
  laptop.said = { stands: 'needs_you', words: '로그인 필요', takes: [] };
  const at = new Date(Date.now() + 3_600_000);
  mac.waiting = { reason: 'rest', until: at.toISOString() };
  pc.waiting = { reason: 'stopped' };
  server.push({ kind: 'progress', id: 'pace' });
  await page.getByText(/쉬었다가 이어서 받습니다 · .*에 다시 시작/).first().waitFor();
  await page.getByText(/직접 눌러야 다시 시작/).first().waitFor();
  const text = await page.locator('main').innerText();
  assert.ok(text.includes('인스타그램이 계속 요청을 막습니다'));
  assert.ok(text.includes('쉬는 중'));
  assert.ok(text.includes('로그인 필요'), 'the computer says it of itself');
  assert.ok(!/slow_down|stopped|limit/.test(text), 'no raw code');
  // A day that is full stays the reason in its last hour, and a short limit is not told as one.
  const soon = new Date(Date.now() + 40 * 60_000).toISOString();
  mac.waiting = { reason: 'limit', limit: 'day', until: soon };
  pc.waiting = { reason: 'limit', until: soon };
  server.push({ kind: 'progress', id: 'pace' });
  await page.getByText(/하루에 받을 양을 다 받아 앱이 쉬는 중입니다 · .*에 다시 시작/).first().waitFor();
  await page.getByText(/계정을 지키려고 천천히 가고 있습니다 · /).first().waitFor();
});

test('progress changes without reloading', async (t) => {
  const { page, server } = await open(t, '/app');
  await page.getByText('40 / 212').waitFor();
  await page.evaluate(() => (window.stayed = true));
  server.state.progress.running[0].post = 41;
  server.push({ kind: 'progress', id: 'job-0' });
  await page.getByText('41 / 212').waitFor();
  assert.equal(await page.evaluate(() => window.stayed), true);
});

test('many events cause few readings', async (t) => {
  const { page, server } = await open(t, '/app');
  await page.getByText('40 / 212').waitFor();
  const before = server.state.reads;
  for (let i = 0; i < 50; i++) server.push({ kind: 'progress', id: 'job-0' });
  await page.waitForTimeout(2_500);
  assert.ok(server.state.reads - before <= 2, `${server.state.reads - before} readings`);
});

test('a lost connection is said, what was shown stays, and it catches up', async (t) => {
  const { page, server } = await open(t, '/app');
  await page.getByText('40 / 212').waitFor();
  server.state.down = true;
  server.cut();
  await page.getByText('서버에 닿지 않습니다').waitFor();
  await page.getByText('다시 연결 중').waitFor();
  assert.ok(await page.getByText('40 / 212').isVisible());
  server.state.progress.running[0].post = 99;
  server.state.down = false;
  await page.getByText('99 / 212').waitFor({ timeout: 15_000 });
  await page.getByText('실시간').waitFor();
  assert.equal(await page.getByText('서버에 닿지 않습니다').count(), 0);
});

test('an ended session says so and leads back to the same screen', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await rows(page).first().waitFor();
  server.state.signedIn = false;
  server.cut();
  await page.getByText('로그인이 끝났습니다').waitFor();
  assert.equal(
    await page.getByRole('link', { name: '다시 로그인' }).getAttribute('href'),
    '/login?next=%2Fapp%2Fprofiles',
  );
});

test('search, filters and further pages reach every profile', async (t) => {
  const { page } = await open(t, '/app/profiles');
  await rows(page).first().waitFor();
  assert.equal(await rows(page).count(), 100);
  await page.getByRole('button', { name: /더 보기 \(/ }).scrollIntoViewIfNeeded();
  await page.waitForFunction(() => document.querySelectorAll('.sui-row').length >= 200);
  await page.getByLabel('프로필 찾기').fill('_0999');
  await page.getByText('프로필 1개').waitFor();
  assert.equal(await rows(page).count(), 1);
  await page.getByLabel('프로필 찾기').fill('없는이름');
  await page.getByText('찾는 프로필이 없습니다').waitFor();
  await page.getByLabel('프로필 찾기').fill('');
  await page.getByRole('radio', { name: '꺼짐' }).click();
  await page.getByText('프로필 59개').waitFor();
});

test('a profile is switched off and on in the list', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  const control = page.getByRole('switch', { name: /^demo_haru_0001 \(.+\) 수집$/ });
  await control.click();
  await page.getByText(/demo_haru_0001 \(.+\) 수집을 껐습니다/).waitFor();
  assert.equal(await control.getAttribute('aria-checked'), 'false');
  await control.click();
  await page.getByText(/demo_haru_0001 \(.+\) 수집을 켰습니다/).waitFor();
  assert.deepEqual(
    server.state.changes.map((c) => [c.path, c.version]),
    [
      ['/web/v1/profiles/1/pause', 1],
      ['/web/v1/profiles/1/resume', 2],
    ],
  );
});

test('a profile is added, with its folder following its name', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByLabel('인스타그램 이름').fill('demo_new');
  assert.equal(await page.getByLabel('NAS 폴더').inputValue(), 'demo_new');
  await page.getByRole('button', { name: '추가', exact: true }).click();
  await page.getByText(/추가했습니다. 앱이 다음에 수집을 시작할 때부터/).waitFor();
  await rows(page).filter({ hasText: 'demo_new' }).waitFor();
  assert.equal(server.state.changes[0].folder, 'demo_new');
});

test('a refused name or folder is said at its field and nothing is lost', async (t) => {
  const { page } = await open(t, '/app/profiles');
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByLabel('인스타그램 이름').fill('demo_haru_0001');
  await page.getByRole('button', { name: '추가', exact: true }).click();
  await page.getByText('이미 있는 이름입니다').waitFor();
  assert.equal(await page.getByLabel('인스타그램 이름').inputValue(), 'demo_haru_0001');
});

test('an answer that arrives after its form was closed is said and leaves the new form', async (t) => {
  const { page } = await open(t, '/app/profiles');
  await rows(page).first().waitFor();
  // The answer waits for the new form and not for a time, which a busy computer may need to get there.
  const typed = Promise.withResolvers();
  await page.route('**/web/v1/profiles', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback();
    await typed.promise;
    await route.fallback();
  });
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByLabel('인스타그램 이름').fill('demo_haru_0001');
  await page.getByRole('button', { name: '추가', exact: true }).click();
  await page.getByRole('button', { name: '닫기' }).click();
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByLabel('인스타그램 이름').fill('second_typing');
  typed.resolve();
  await page.getByText(/demo_haru_0001: 이미 있는 이름입니다/).waitFor();
  assert.equal(await page.getByLabel('인스타그램 이름').inputValue(), 'second_typing');
});

test('an edit made elsewhere is not lost and not overwritten unseen', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await rows(page).nth(99).waitFor();
  await page.getByRole('button', { name: /demo_dahye_0064/ }).click();
  await page.getByLabel('NAS 폴더').fill('새 폴더');
  // Meanwhile the present administration page renames the profile.
  Object.assign(server.state.profiles[63], { username: 'demo_renamed', version: 2 });
  await page.getByRole('button', { name: '저장' }).click();
  await page.getByText('그사이 다른 곳에서 바뀌었습니다').waitFor();
  assert.equal(await page.getByLabel('인스타그램 이름').inputValue(), 'demo_renamed');
  assert.equal(await page.getByLabel('NAS 폴더').inputValue(), '새 폴더');
  await page.getByRole('button', { name: '저장' }).click();
  await page.getByText(/demo_renamed \(.+\) 프로필을 저장했습니다/).waitFor();
  assert.equal(server.state.profiles[63].folder, '새 폴더');
});

test('removing says that photos stay, waits for running work and can be undone', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await page.getByRole('button', { name: /demo_haru_0001/ }).click();
  await page.getByRole('button', { name: '수집에서 빼기' }).first().click();
  await page.getByText(/사진과 수집 기록은 지우지 않습니다/).waitFor();
  await page.getByRole('button', { name: '수집에서 빼기' }).first().click();
  await page.getByText('지금 수집 중인 프로필입니다').waitFor();
  await page.getByRole('button', { name: '닫기' }).click();
  // Work that only waits does not hold a profile back.
  const waits = server.state.profiles[8];
  assert.ok(waits.work.waiting);
  await page.getByRole('button', { name: new RegExp(`^${waits.username}`) }).click();
  await page.getByRole('button', { name: '수집에서 빼기' }).first().click();
  assert.equal(server.state.changes.length, 1, 'nothing before the second answer');
  await page.getByRole('button', { name: '수집에서 빼기' }).first().click();
  await page.getByText(/뺐습니다. 사진과 기록은 그대로/).waitFor();
  assert.equal(waits.state, 'archived');
  await page.getByText('프로필 999개').waitFor();
  await page.getByRole('button', { name: '되돌리기' }).click();
  await page.getByText(/다시 넣고 수집을 켰습니다/).waitFor();
  assert.equal(waits.state, 'on');
});

test('a removed profile is found apart and put back', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await rows(page).first().waitFor();
  await page.getByRole('radio', { name: '뺀 프로필' }).click();
  await page.getByText('뺀 프로필이 없습니다').waitFor();
  const away = server.state.profiles[63];
  away.state = 'archived';
  server.push({ kind: 'profile', id: '64' });
  await page.getByText('프로필 1개').waitFor();
  assert.equal(await page.getByRole('switch').count(), 0);
  await page.getByRole('button', { name: `${away.username} 다시 넣기` }).click();
  await page.getByText('프로필 0개').waitFor();
  assert.equal(away.state, 'on');
});

test('a priority is changed in the list and brings the profile forward', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  const name = 'demo_dahye_0064';
  await page.getByLabel('프로필 찾기').fill('0064');
  await page.getByText('프로필 1개').waitFor();
  await page.getByLabel(`${name} 우선순위`).selectOption('highest');
  await page.getByText(/demo_dahye_0064 \(.+\) 우선순위: 가장 높음. 다음 전체 수집부터 적용됩니다/).waitFor();
  assert.deepEqual(
    server.state.changes.map((c) => [c.path, c.priority]),
    [['/web/v1/profiles/64/priority', 'highest']],
  );
  await page.getByLabel('프로필 찾기').fill('');
  await page.getByText('프로필 1,000개').waitFor();
  assert.match(await rows(page).first().innerText(), new RegExp(name));
});

test('the form saves only what changed, and a new profile can start with a priority', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await page.getByRole('button', { name: /demo_dahye_0064/ }).click();
  await page.getByRole('radio', { name: '높음', exact: true }).click();
  await page.getByRole('button', { name: '저장' }).click();
  await page.getByText(/저장했습니다/).waitFor();
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByLabel('인스타그램 이름').fill('https://www.instagram.com/Demo_Pasted/?hl=ko');
  assert.equal(await page.getByLabel('인스타그램 이름').inputValue(), 'demo_pasted');
  await page.getByRole('radio', { name: '가장 높음' }).click();
  await page.getByRole('button', { name: '추가', exact: true }).click();
  await page.getByText(/demo_pasted 프로필을 추가했습니다/).waitFor();
  assert.deepEqual(
    server.state.changes.map((c) => [c.path, c.priority ?? c.username]),
    [
      ['/web/v1/profiles/64/priority', 'high'],
      ['/web/v1/profiles', 'demo_pasted'],
      ['/web/v1/profiles/1001/priority', 'highest'],
    ],
  );
});

test('posts that were skipped are shown with the reason and asked for again', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  await page.getByRole('button', { name: /^demo_haru_0001/ }).click();
  const skipped = page.getByRole('region', { name: '건너뛴 포스트' });
  await skipped.getByRole('heading', { name: '건너뛴 포스트 60개' }).waitFor();
  const posts = skipped.getByRole('listitem');
  assert.match(await posts.nth(1).textContent(), /지워졌거나 볼 수 없는 포스트입니다.*다시 받기를 누르면 받습니다/);
  assert.match(await posts.nth(2).textContent(), /사진 3장이 NAS에 없습니다/);
  assert.match(await posts.nth(5).textContent(), /사람이 없어 저장하지 않은 사진입니다/);
  assert.deepEqual(await smallTargets(page), []);
  await skipped.getByRole('button', { name: '더 보기 (50 / 60)' }).click();
  await posts.nth(59).waitFor();
  await skipped.getByRole('button', { name: 'demo_post_2 다시 받기' }).click();
  await posts.nth(1).getByText('다음 수집 때 다시 받습니다').waitFor();
  assert.equal(server.state.skipped[1][2].next, 'later');
  await skipped.getByRole('button', { name: '모두 다시 받기' }).click();
  await posts.nth(2).getByText('다음 수집 때 다시 받습니다').waitFor();
  assert.equal(server.state.skipped[1][5].next, 'next_run');
  // A profile without any has no such part.
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: /^demo_yuna_0004/ }).click();
  await page.getByRole('textbox', { name: '인스타그램 이름' }).waitFor();
  assert.equal(await skipped.count(), 0);
});

test('a name that is not found can be added at once', async (t) => {
  const { page } = await open(t, '/app/profiles');
  await page.getByLabel('프로필 찾기').fill('demo_unknown');
  await page.getByRole('button', { name: 'demo_unknown 추가하기' }).click();
  assert.equal(await page.getByLabel('인스타그램 이름').inputValue(), 'demo_unknown');
});

test('a change whose answer was lost is repeated as the same request', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  const control = page.getByRole('switch', { name: /^demo_haru_0001 \(.+\) 수집$/ });
  await control.waitFor();
  let cut = true;
  await page.route('**/pause', async (route) => {
    if (!cut) return route.fallback();
    cut = false;
    await route.fetch();
    await route.abort();
  });
  await control.click();
  await page.getByText(/demo_haru_0001 \(.+\): 서버에 닿지 않습니다/).waitFor();
  // The list was read again and shows what was saved, so switch it back and off once more.
  await page.waitForFunction(
    () => document.querySelector('[role="switch"]').getAttribute('aria-checked') === 'false',
  );
  assert.equal(server.state.changes.length, 1);
});

test('a new version is shown, and one that changes the database asks once', async (t) => {
  const { page, server } = await open(t, '/app');
  await page.getByText('· 앱 0.00.12').first().waitFor();
  await page.goto(`${server.url}/app/server`);
  await page.getByText('서버 0.00.12').waitFor();
  await page.getByText('DB 3').waitFor();
  await page.getByText('최신 버전입니다.').waitFor();
  const next = { version: '0.00.13', build: 162, notes: ['갤러리 추가'], notes_en: ['A gallery'], changes_database: true };
  server.state.update = { ...server.state.update, state: 'waiting_for_owner', next };
  server.cut();
  await page.getByText('새 버전(0.00.13)을 설치할까요?').waitFor();
  assert.equal(await page.getByText('갤러리 추가').count(), 1);
  assert.deepEqual(await smallTargets(page), []);
  assert.equal(await sideways(page), 0);
  await page.getByRole('button', { name: '설치', exact: true }).click();
  await page.getByRole('button', { name: '곧 설치합니다' }).waitFor();
  assert.equal(server.state.changes.length, 1);
  assert.equal(server.state.changes[0].build, 162);
  server.state.update = { ...server.state.update, state: 'waiting_for_work' };
  await page.getByText('하던 수집이 끝나면 새 버전(0.00.13)을 설치합니다.').waitFor();
  server.state.update = { version: '0.00.13', build: 162, database: 3, automatic: true, checked_at: null, state: 'up_to_date' };
  await page.getByText('서버가 새 버전(0.00.13)으로 바뀌었습니다').waitFor();
  await page.getByRole('button', { name: '새로 고침' }).click();
  await page.getByText('서버 0.00.13').waitFor();
  assert.equal(await page.getByText('바뀌었습니다').count(), 0);
});

test('all work is stopped with one button and started again', async (t) => {
  const { page, server } = await open(t, '/app/server');
  await page.getByRole('button', { name: '모두 멈추기' }).click();
  await page.getByRole('dialog').getByRole('button', { name: '멈추기', exact: true }).click();
  await page.getByText('하던 일을 마치고 있습니다').waitFor();
  await page.getByText('수집을 마치는 컴퓨터 1대, 저장할 사진 2장').waitFor();
  assert.deepEqual(await smallTargets(page), []);
  assert.equal(await sideways(page), 0);
  server.state.maintenance = { state: 'stopped', since: null, left: { computers: 0, photos: 0, captions: 0 } };
  await page.getByText('이제 NAS나 컴퓨터를 꺼도 됩니다').waitFor();
  await page.getByRole('button', { name: '다시 시작' }).click();
  await page.getByText('NAS에 쓸 수 있는지 확인합니다').waitFor();
  server.state.maintenance = { state: 'working', left: { computers: 0, photos: 0, captions: 0 } };
  await page.getByRole('button', { name: '모두 멈추기' }).waitFor();
  assert.deepEqual(server.state.changes.map((change) => change.stop), [true, false]);
});

test('a version that was taken back can be tried again', async (t) => {
  const { page, server } = await open(t, '/app/profiles');
  const next = { version: '0.00.13', build: 162, notes: [], changes_database: false };
  server.state.update = { ...server.state.update, problem: 'went_back', next };
  server.cut();
  await page.getByText('새 버전에 문제가 있어 이전 버전으로 되돌렸습니다').waitFor();
  await page.getByRole('button', { name: '0.00.13 다시 설치' }).click();
  await page.getByRole('button', { name: '곧 다시 합니다' }).waitFor();
  assert.equal(server.state.changes[0].path, '/web/v1/update/agree');
});

test('the committed build is the build of the sources', async (t) => {
  const fresh = await mkdtemp(join(tmpdir(), 'muselens-web-'));
  t.after(() => rm(fresh, { recursive: true, force: true }));
  const script = fileURLToPath(new URL('../scripts/build.mjs', import.meta.url));
  const committed = fileURLToPath(new URL('../dist', import.meta.url));
  await promisify(execFile)(process.execPath, [script, fresh]);
  const list = async (dir) => [...(await readdir(dir)), ...(await readdir(join(dir, 'assets')))].sort();
  assert.deepEqual(await list(committed), await list(fresh));
  for (const file of ['index.html', 'icon.svg', 'pages.css', 'assets.rs'])
    assert.equal(await readFile(join(committed, file), 'utf8'), await readFile(join(fresh, file), 'utf8'));
});

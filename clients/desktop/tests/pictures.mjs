// Pictures of the collect screen in every state, drawn by the real screens from invented data.
// node tests/pictures.mjs <folder> [state ...]
// First, as it may stop the clock.
import '../../../ui/tests/korean.mjs';
import { all, screenOf } from './fixtures/screen.mjs';
import { mkdir } from 'node:fs/promises';
import { chromium } from 'playwright';
import { object, person } from './fixtures/portraits.mjs';
import { PAGE, SIGN_IN } from './fixtures/scenes.mjs';

const out = process.argv[2];
if (!out) throw new Error('Where do the pictures go?');
await mkdir(out, { recursive: true });
const wanted = process.argv.slice(3);
const shots = Object.keys(all).filter((name) => !wanted.length || wanted.includes(name)).map((name) => ({ name, view: name, ...(name.startsWith('health') ? { screen: '상태' } : {}) }));
if (!wanted.length)
  shots.push(
    ...['working', 'idle', 'paused', 'resting'].map((view) => ({ name: `${view}-dark`, view, theme: 'dark' })),
    ...[[1280, 860], [1024, 720], [720, 600], [1920, 1200]].flatMap(([width, height]) =>
      ['working', 'idle'].map((view) => ({ name: `${view}-${width}`, view, width, height }))),
    ...['light', 'dark'].flatMap((theme) =>
      [['captions', '캡션'], ['settings', '설정'], ['profiles', '프로필'], ['history', '기록']].map(([name, screen]) => ({ name: theme === 'dark' ? `${name}-dark` : name, view: 'working', theme, screen }))),
    { name: 'health-dark', view: 'health', theme: 'dark', screen: '상태' },
    ...[['captions', '캡션'], ['settings', '설정'], ['profiles', '프로필'], ['history', '기록']].map(([name, screen]) => ({ name: `${name}-720`, view: 'working', width: 720, height: 600, screen })),
    { name: 'health-720', view: 'health', width: 720, height: 600, screen: '상태' },
  );
if (!wanted.length || wanted.includes('computers'))
  shots.push({ name: 'computers-dark', view: 'computers', theme: 'dark' }, ...[[1103, 738], [720, 600]].flatMap(([width, height]) => ['computers', 'computers-mixed', 'computers-two'].map((view) => ({ name: `${view}-${width}`, view, width, height }))));
if (wanted.includes('unread'))
  shots.push(...[720, 1024, 1920].flatMap((width) => ['수집', '설정', '프로필'].map((screen, i) => ({ name: `unread-${width}-${i}`, view: 'unread', width, height: 720, screen }))));
// The card behind the version, with the words the updater has for it.
if (!wanted.length || wanted.includes('version'))
  shots.push(
    ...['light', 'dark'].flatMap((theme) => ['latest', 'ready', 'failed'].map((card) => ({ name: `version-${card}-${theme}`, view: 'working', theme, card }))),
    { name: 'version-720', view: 'working', width: 720, height: 600, card: 'latest' },
    { name: 'version-fetching', view: 'idle', card: 'fetching' },
    { name: 'version-settings', view: 'idle', card: 'latest', screen: '설정', press: '버전과 업데이트' },
  );
if (!wanted.length || wanted.includes('connecting')) shots.push(...['unconnected', 'connecting', 'declined'].flatMap((view) => ['light', 'dark'].map((theme) => ({ name: `connect-${view}-${theme}`, view, theme, screen: '설정' }))), { name: 'connecting-720', view: 'connecting', width: 720, height: 600 });
// The rows of profiles, as wide as windows are. Below they are looked at for words that are cut.
if (!wanted.length || wanted.includes('strip'))
  shots.push(...[720, 800, 1010, 1011, 1024, 1103, 1280, 1440, 1512, 1600, 1701, 1728, 1920].flatMap((width) => [undefined, '프로필 찾기'].map((press) => ({ name: `strip-${width}${press ? '-find' : ''}`, view: 'library', theme: 'dark', width, height: width < 1000 ? 600 : 860, press }))));
if (!wanted.length || wanted.includes('caption-other')) shots.push(...[[720, 600], [1024, 720], [1280, 860]].flatMap(([width, height]) => ['caption-other', 'idle'].map((view) => ({ name: `${view === 'idle' ? 'caption-idle' : view}-${width}`, view, width, height }))));
if (!wanted.length || wanted.includes('hours')) shots.push(...['light', 'dark'].map((theme) => ({ name: `hours-${theme}`, view: 'idle', theme, screen: '설정', press: '시간 바꾸기' })));
if (!wanted.length || wanted.includes('refused')) shots.push(...['refused', 'lowered'].flatMap((view) => [{ name: `${view}-dark`, view, theme: 'dark' }, { name: `${view}-720`, view, width: 720, height: 600 }]), { name: 'lowered-settings', view: 'lowered', screen: '설정' });
// Before captions were ever set up here.
const setups = {
  'setup-ready': { state: 'ready', models: ['qwen4:35b-a3b', 'demo-vision:8b'] },
  'setup-no-ollama': { state: 'captions_no_ollama', models: [] },
};
for (const name of Object.keys(setups)) if (!wanted.length || wanted.includes(name)) shots.push(...['light', 'dark'].map((theme) => ({ name: `${name}-${theme}`, view: 'idle', theme, screen: '캡션', setup: setups[name] })));
// Computers that another app or the command line put into the setting.
const offers = [{ name: '다락 PC', address: 'http://10.0.0.3:11434', model: 'demo-vision:8b', changed: false }, { name: '', address: 'http://127.0.0.1:11434', model: 'demo-vision:30b', changed: true }];
if (!wanted.length || wanted.includes('offers')) shots.push(...['light', 'dark'].map((theme) => ({ name: `offers-${theme}`, view: 'working', theme, screen: '캡션', offers })), { name: 'offers-720', view: 'working', width: 720, height: 600, screen: '캡션', offers });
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
// Photos that were not saved.
const dropped = Array.from({ length: 90 }, (_, i) => ({
  src: i % 9 === 0 && i < 30 ? person(i) : `${object((i % 3) + 1)}#${i}`, score: 0.3 - i * 0.003,
  profile: ['sample.account', 'demo_travel', 'a_very_long.name_of_an_account'][i % 3], post: `p${i}`, slide: 1, at: Date.now() - i * 36e5, asked: i === 2 || i === 9,
}));
const views = { dropped, 'dropped-none': [] };
for (const name of Object.keys(views)) if (!wanted.length || wanted.includes(name)) shots.push(...['light', 'dark'].map((theme) => ({ name: theme === 'dark' ? `${name}-dark` : name, view: 'idle', theme, screen: '설정', dropped: views[name], press: '받지 않은 사진 보기' })));
if (!wanted.length || wanted.includes('dropped')) shots.push({ name: 'dropped-720', view: 'idle', screen: '설정', width: 720, height: 600, dropped, press: '받지 않은 사진 보기' }, { name: 'dropped-settings', view: 'idle', screen: '설정', dropped },
  { name: 'dropped-large', view: 'idle', screen: '설정', dropped, press: '받지 않은 사진 보기', photo: 0 }, { name: 'dropped-asked', view: 'idle', screen: '설정', dropped, press: '받지 않은 사진 보기', photo: 2 }, { name: 'dropped-refused', view: 'idle', screen: '설정', dropped, press: '받지 않은 사진 보기', photo: 1, then: '이 사진 받기' });
// One of the finished photos large, and the question before another profile is taken up.
if (!wanted.length || wanted.includes('below'))
  shots.push(
    ...[['light', 1728, 1080], ['dark', 1728, 1080], ['dark', 1103, 738]].flatMap(([theme, width, height]) =>
      [['', undefined], ['-large', '크게 보기: woman with a chestnut'], ['-switch', '지우']].map(([name, press]) => ({ name: `below${name}-${theme}-${width}`, view: 'many', theme, width, height, press }))),
  );
// The band of readings, and later in its round.
if (!wanted.length || wanted.includes('ticker'))
  shots.push(
    ...['light', 'dark'].map((theme) => ({ name: `ticker-${theme}`, view: 'working', theme, passed: 900 })),
    ...['light', 'dark'].map((theme) => ({ name: `ticker-work-${theme}`, view: 'working', theme })),
    { name: 'ticker-720', view: 'working', width: 720, height: 600 },
  );
// The top bar beside the window buttons, with the longest words it has. At each width it must fit.
if (!wanted.length || wanted.includes('bar'))
  for (const platform of ['mac', 'windows']) for (const [width, height] of [[720, 600], [1024, 720]]) shots.push({ name: `bar-${platform}-${width}`, view: 'health', platform, width, height, bar: true });
const browser = await chromium.launch();
const queue = [...shots];
async function worker() {
  for (let shot = queue.shift(); shot; shot = queue.shift()) {
    const { name, view, theme = 'light', width = 1600, height = 1000, screen, card, press, line, passed, setup, offers, dropped = [], photo, then, platform = 'mac', bar } = shot;
    const page = await screenOf(browser, { view: all[view], theme, width, height, platform, card, setup, offers, trial: line?.trial, judged: line?.photos ?? judged, dropped });
    page.on('pageerror', (error) => console.error(name, error));
    if (screen) await page.locator('.sui-appbar nav').getByRole('button', { name: new RegExp(`^${screen}`) }).click();
    if (line) {
      await page.getByRole('button', { name: '기준 자세히 정하기' }).click();
      for (let i = 0; i < (line.move ?? 0); i++) await page.getByRole('slider').press('ArrowRight');
    }
    await page.evaluate((html) => {
      const slot = document.querySelector('.browser-slot');
      if (slot) slot.style.position = 'relative', (slot.innerHTML = html);
    }, view === 'login' ? SIGN_IN : PAGE);
    if (press) await page.getByRole('button', { name: press }).first().click();
    else if (card) await page.locator('.version').click();
    if (photo !== undefined) await page.getByRole('button', { name: '크게 보기' }).nth(photo).click();
    if (then) await page.getByRole('button', { name: then }).click();
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(700);
    if (passed) await page.locator('.sui-ticker canvas').evaluate((sign, at) => (sign.style.transform = `translateX(${-at}px)`), passed);
    const sides = await page.evaluate(() => {
      const note = document.querySelector('.said > .sui-notice')?.getBoundingClientRect();
      const main = document.querySelector('main');
      if (!note || !main) return [];
      const room = getComputedStyle(main);
      const box = main.getBoundingClientRect();
      return [note.left - box.left - parseFloat(room.paddingLeft), box.right - parseFloat(room.paddingRight) - note.right];
    });
    if (sides.some((by) => Math.abs(by) > 0.5)) console.log(`${name}, OUT OF line with the note above:`, sides.join(' '));
    const strip = await page.evaluate(() => [...document.querySelectorAll('.strip-rows ul')].map((row) => {
      const cut = [...row.querySelectorAll('small')].filter((words) => {
        // Parts of a pixel are enough to cut a number.
        const said = document.createRange();
        said.selectNodeContents(words);
        return said.getBoundingClientRect().width > words.getBoundingClientRect().width + 0.01;
      }).map((words) => words.textContent);
      return { shown: Math.round(row.clientWidth / (row.firstElementChild?.clientWidth || 1)), cut: [...new Set(cut)] };
    }));
    if (strip.some(({ cut }) => cut.length) || name.startsWith('strip-')) console.log(name, ...strip.map(({ shown, cut }) => `${shown} in a row${cut.length ? `, CUT ${cut.join(' ')}` : ''}`));
    if (bar)
      for (const said of ['서버와 연결됨', '서버 답을 읽지 못함'])
        for (let wide = 720; wide <= 1500; wide += 10) {
          await page.setViewportSize({ width: wide, height });
          const [free, ...parts] = await page.evaluate((words) => {
            const status = document.querySelector('.link-state .sui-status');
            status.lastChild.textContent = words;
            const header = document.querySelector('.sui-appbar');
            const inside = [...document.querySelectorAll('.sui-brand, .sui-nav button, .link-state')].map((part) => part.getBoundingClientRect());
            return [innerWidth - parseFloat(getComputedStyle(header).paddingRight), ...inside.flatMap(({ left, right }) => [left, right])];
          }, said);
          if ([...parts, free].some((at, i, all) => i > 0 && at < all[i - 1] - 0.5)) console.log(`${name} at ${wide}, CUT ${said}`, free, parts.map(Math.round).join(' '));
        }
    if (bar) await page.setViewportSize({ width, height });
    await page.screenshot({ path: `${out}/${name}.png` });
    await page.close();
  }
}
await Promise.all(Array.from({ length: 6 }, worker));
await browser.close();

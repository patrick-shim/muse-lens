// The parts in a real browser: width, finger targets, themes, keyboard, motion. Needs
// `node scripts/build.mjs` first.
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { after, before, test } from 'node:test';
import { chromium } from 'playwright';

const gallery = new URL('../out/gallery/index.html', import.meta.url).href;
const SCREENS = ['collect', 'profiles', 'progress', 'captions', 'settings'];
const PHONE = { width: 390, height: 844 };
const DESKTOP = { width: 1600, height: 1000 };
let browser;
before(async () => (browser = await chromium.launch()));
after(() => browser.close());

async function open(t, screen, { viewport = DESKTOP, theme = '', ...context } = {}) {
  const page = await browser.newPage({ viewport, ...context });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
  t.after(async () => {
    await page.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(`${gallery}?s=${screen}${theme && `&t=${theme}`}`);
  await page.locator('h1').waitFor();
  return page;
}

test('no screen scrolls sideways and every target takes a finger on a phone', async (t) => {
  for (const screen of SCREENS)
    for (const width of [320, 390, 768]) {
      const page = await open(t, screen, {
        viewport: { width, height: 844 },
        hasTouch: true,
        isMobile: true,
      });
      const sideways = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      assert.equal(sideways, 0, `${screen} at ${width}`);
      const small = await page.evaluate(() =>
        [...document.querySelectorAll('button, input, [role="slider"]')]
          .map((e) => [e, (e.closest('.sui-input') ?? e).getBoundingClientRect()])
          .filter(([, box]) => box.width && (box.width < 43.5 || box.height < 43.5))
          .map(([e, box]) => `${e.ariaLabel ?? e.textContent} ${box.width}x${box.height}`),
      );
      assert.deepEqual(small, [], `${screen} at ${width}`);
    }
});

test('the menu is at the bottom of a phone and at the top of a desktop', async (t) => {
  const phone = await open(t, 'profiles', { viewport: PHONE });
  const low = await phone.getByRole('navigation').boundingBox();
  assert.equal(Math.round(low.y + low.height), PHONE.height);
  const wide = await open(t, 'profiles');
  assert.ok((await wide.getByRole('navigation').boundingBox()).y < 20);
});

// WCAG contrast of the words on their grounds, from the colors the browser uses.
const contrasts = () => {
  const style = getComputedStyle(document.documentElement);
  const light = (name) => {
    const hex = style.getPropertyValue(name).trim().slice(1);
    const [r, g, b] = [0, 2, 4]
      .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  return [
    ...['--text', '--text-2', '--text-3'].flatMap((c) => [
      [c, '--bg'],
      [c, '--surface'],
    ]),
    ['--ok', '--ok-bg'],
    ['--warn', '--warn-bg'],
    ['--bad', '--bad-bg'],
    ['--on-select', '--select'],
    ['--on-other', '--other'],
    ['--on-ink', '--ink'],
  ].map(([a, b]) => {
    const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
    return [`${a} on ${b}`, (high + 0.05) / (low + 0.05)];
  });
};

test('light and dark follow the device until one is chosen, and words stay readable', async (t) => {
  const ground = (page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const LIGHT = 'rgb(238, 240, 248)';
  const DARK = 'rgb(20, 21, 43)';
  const page = await open(t, 'settings', { colorScheme: 'light' });
  assert.equal(await ground(page), LIGHT);
  await page.emulateMedia({ colorScheme: 'dark' });
  assert.equal(await ground(page), DARK);
  await page.getByRole('radio', { name: '밝게' }).click();
  assert.equal(await ground(page), LIGHT);
  await page.getByRole('radio', { name: '어둡게' }).click();
  await page.emulateMedia({ colorScheme: 'light' });
  assert.equal(await ground(page), DARK);
  for (const theme of ['light', 'dark']) {
    const themed = await open(t, 'progress', { theme });
    for (const [pair, ratio] of await themed.evaluate(contrasts))
      assert.ok(ratio >= 4.5, `${theme}: ${pair} is ${ratio.toFixed(2)}`);
  }
});

test('switches and answers work with the keyboard', async (t) => {
  const page = await open(t, 'settings', { theme: 'light' });
  const toggle = page.getByRole('switch', { name: '자동으로 이어서 수집' });
  await toggle.focus();
  await page.keyboard.press('Space');
  assert.equal(await toggle.getAttribute('aria-checked'), 'false');
  await page.getByRole('radio', { name: '밝게' }).focus();
  await page.keyboard.press('ArrowRight');
  const dark = page.getByRole('radio', { name: '어둡게' });
  assert.equal(await dark.getAttribute('aria-checked'), 'true');
  assert.ok(await dark.evaluate((e) => e === document.activeElement));
  await page.keyboard.press('ArrowRight');
  const first = page.getByRole('radio', { name: '기기처럼' });
  assert.equal(await first.getAttribute('aria-checked'), 'true');
  // Only the chosen answer is in the tab order.
  assert.equal(await page.locator('[role="radio"][tabindex="0"]').count(), 1);
});

test('the line and the order of computers move with arrows and with a pointer', async (t) => {
  const page = await open(t, 'captions');
  const line = page.getByRole('slider', { name: '넘기는 기준' });
  const value = async () => Number(await line.getAttribute('aria-valuenow'));
  await line.focus();
  await page.keyboard.press('ArrowRight');
  assert.equal(await value(), 7);
  await page.keyboard.press('Home');
  assert.equal(await value(), 1);
  await page.keyboard.press('ArrowLeft');
  assert.equal(await value(), 1);
  await page.keyboard.press('End');
  assert.equal(await value(), 10);

  const rail = await page.locator('.sui-line').boundingBox();
  const held = await line.boundingBox();
  await page.mouse.move(held.x + held.width / 2, held.y + held.height / 2);
  await page.mouse.down();
  await page.mouse.move(rail.x + rail.width * 0.4, rail.y + rail.height / 2, { steps: 5 });
  await page.mouse.up();
  assert.equal(await value(), 4);
  // The handle stands over the dashed line.
  const dashed = await page.locator('.sui-speed-limit u').boundingBox();
  const handle = await line.boundingBox();
  assert.ok(handle.x <= dashed.x + 2 && dashed.x <= handle.x + handle.width + 2);
  assert.ok(Math.abs(dashed.x - (rail.x + rail.width * 0.4)) < 4);

  const names = () => page.locator('.sui-speed h2').allTextContents();
  const clean = async () => (await names()).map((n) => n.trim());
  await page.getByRole('button', { name: /^이 Mac 순서/ }).focus();
  await page.keyboard.press('ArrowDown');
  assert.deepEqual(await clean(), ['Windows PC', '이 Mac', '서버']);
  // The focus moves with the row, so a second press goes on.
  await page.keyboard.press('ArrowDown');
  assert.deepEqual(await clean(), ['Windows PC', '서버', '이 Mac']);

  const grip = await page.getByRole('button', { name: /^이 Mac 순서/ }).boundingBox();
  const top = await page.locator('li.sui-speed').first().boundingBox();
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  await page.mouse.move(grip.x + grip.width / 2, top.y + top.height / 2, { steps: 12 });
  await page.mouse.up();
  assert.deepEqual(await clean(), ['이 Mac', 'Windows PC', '서버']);

  // Down two places in one gesture.
  const handle2 = await page.getByRole('button', { name: /^이 Mac 순서/ }).boundingBox();
  const last = await page.locator('li.sui-speed').last().boundingBox();
  await page.mouse.move(handle2.x + handle2.width / 2, handle2.y + handle2.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle2.x + handle2.width / 2, last.y + last.height / 2, { steps: 20 });
  await page.mouse.up();
  assert.deepEqual(await clean(), ['Windows PC', '서버', '이 Mac']);
  // Nothing keeps following the pointer afterwards.
  await page.mouse.move(handle2.x, top.y + top.height / 2, { steps: 8 });
  assert.deepEqual(await clean(), ['Windows PC', '서버', '이 Mac']);
});

test('a dialog keeps the focus, closes with Escape and gives the focus back', async (t) => {
  for (const viewport of [PHONE, DESKTOP]) {
    const page = await open(t, 'profiles', { viewport });
    const add = page.getByRole('button', { name: '프로필 추가' });
    const dialog = page.getByRole('dialog', { name: '프로필 추가' });
    await add.focus();
    for (let round = 0; round < 3; round += 1) {
      await page.keyboard.press('Enter');
      await dialog.waitFor();
      for (let step = 0; step < 8; step += 1) {
        await page.keyboard.press('Tab');
        assert.ok(
          await page.evaluate(() => {
            const at = document.activeElement;
            return at === document.body || !!at.closest('dialog');
          }),
        );
      }
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'hidden' });
      assert.ok(await add.evaluate((e) => e === document.activeElement));
    }
    await add.click();
    await page.mouse.click(5, 5);
    await dialog.waitFor({ state: 'hidden' });
  }
});

test('a dialog opened again at once is not closed by its earlier closing', async (t) => {
  const page = await open(t, 'profiles');
  await page.getByRole('button', { name: '프로필 추가' }).click();
  await page.getByRole('dialog').waitFor();
  // The browser tells of a closing only later. Open again before it has.
  const stillOpen = await page.evaluate(async () => {
    const dialog = document.querySelector('dialog');
    const add = [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === '프로필 추가');
    const told = new Promise((done) => dialog.addEventListener('close', done, { once: true }));
    dialog.dispatchEvent(new Event('cancel', { cancelable: true }));
    await Promise.resolve();
    if (dialog.open) throw Error('not closed yet');
    add.click();
    await Promise.resolve();
    if (!dialog.open) throw Error('not opened again');
    await told;
    await new Promise((done) => setTimeout(done, 50));
    return dialog.open;
  });
  assert.ok(stillOpen);
});

test('a dialog that is kept open stays open through Escape', async (t) => {
  const page = await open(t, 'profiles', { theme: 'light' });
  await page.goto(`${gallery}?s=profiles&keep=1`);
  await page.getByRole('button', { name: '프로필 추가' }).click();
  for (let press = 0; press < 4; press += 1) await page.keyboard.press('Escape');
  // The second press closes it, and a busy browser tells of that only after half a second. Then it opens again.
  await page.locator('dialog[open]').waitFor();
});

test('an amount that is not known never looks like a share', async (t) => {
  for (const reducedMotion of ['no-preference', 'reduce']) {
    const page = await open(t, 'progress', { reducedMotion });
    const fill = (still) =>
      page.locator('.sui-progress').first().evaluate((bar, still) => {
        bar.setAttribute('data-unknown', '');
        bar.toggleAttribute('data-still', still);
        const inner = bar.firstElementChild;
        inner.style.width = '';
        const style = getComputedStyle(inner);
        return [parseFloat(style.width) / bar.clientWidth, style.backgroundImage];
      }, still);
    for (const still of reducedMotion === 'reduce' ? [false, true] : [true]) {
      const [share, image] = await fill(still);
      assert.ok(share > 0.99 && image.startsWith('repeating-linear-gradient'), `${share} ${image}`);
    }
  }
});

test('a paused profile stays readable and its switch can be seen', async (t) => {
  for (const theme of ['light', 'dark']) {
    const page = await open(t, 'profiles', { theme });
    const off = page.locator('.sui-row[data-off]');
    const faded = await off.locator('.sui-row-open, .sui-row-state').evaluateAll((all) =>
      all.map((e) => getComputedStyle(e).opacity),
    );
    assert.deepEqual(faded, ['1', '1']);
    const ratio = await page.evaluate(() => {
      const style = getComputedStyle(document.documentElement);
      const light = (name) => {
        const hex = style.getPropertyValue(name).trim().slice(1);
        const [r, g, b] = [0, 2, 4]
          .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
          .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const [a, b] = [light('--switch-off'), light('--surface')].sort((x, y) => x - y);
      return (b + 0.05) / (a + 0.05);
    });
    assert.ok(ratio >= 3, `${theme}: ${ratio}`);
  }
});

test('tabbing on a short phone never leaves the focus under the menu', async (t) => {
  const page = await open(t, 'profiles', { viewport: { width: 390, height: 600 } });
  const menu = (await page.getByRole('navigation').boundingBox()).y;
  for (let step = 0; step < 20; step += 1) {
    await page.keyboard.press('Tab');
    const hidden = await page.evaluate((menu) => {
      const at = document.activeElement;
      if (!at || at.closest('nav') || at === document.body) return null;
      const box = at.getBoundingClientRect();
      return box.top >= menu - 2 ? at.textContent || at.ariaLabel : null;
    }, menu);
    assert.equal(hidden, null);
  }
});

test('search, an empty result and a switch on a profile', async (t) => {
  const page = await open(t, 'profiles');
  await page.getByRole('textbox', { name: '프로필 찾기' }).fill('jiwoo');
  assert.equal(await page.getByRole('listitem').count(), 1);
  await page.getByRole('switch', { name: 'demo_jiwoo 수집' }).click();
  assert.equal(await page.locator('.sui-row[data-off]').count(), 1);
  await page.getByRole('textbox', { name: '프로필 찾기' }).fill('nobody');
  await page.getByRole('heading', { name: '찾는 프로필이 없습니다' }).waitFor();
});

test('motion shows work, stops with the work and with reduced motion', async (t) => {
  const animations = (page) => page.evaluate(() => document.getAnimations().length);
  const page = await open(t, 'collect');
  assert.ok((await animations(page)) > 0);
  const photo = page.locator('.sui-flow-photo[data-photo]').first();
  const before = (await photo.boundingBox()).x;
  await page.locator('#step').click();
  await page.waitForTimeout(700);
  assert.notEqual((await photo.boundingBox()).x, before);
  // What moves without end is drawn without end, and took a whole core. Only news may move things here.
  assert.deepEqual(await page.evaluate(() => document.getAnimations().filter((a) => a.effect.getTiming().iterations === Infinity).map((a) => a.animationName)), []);

  const calm = await open(t, 'collect', { reducedMotion: 'reduce' });
  await calm.locator('#step').click();
  assert.equal(await animations(calm), 0);
  const loading = await open(t, 'progress', { reducedMotion: 'reduce' });
  assert.equal(await animations(loading), 0);
});

test('what moves without end is only moved, turned or faded', async () => {
  const folders = ['../styles/', '../../clients/desktop/src/renderer/styles/'].map((folder) => new URL(folder, import.meta.url));
  const styles = (await Promise.all(folders.map(async (folder) => (await readdir(folder)).map((file) => new URL(file, folder))))).flat();
  const css = (await Promise.all(styles.map((file) => readFile(file, 'utf8')))).join('\n');
  const endless = [...css.matchAll(/animation:\s*([\w-]+)[^;]*\binfinite\b/g)].map(([, name]) => name);
  assert.deepEqual(endless.sort(), ['sui-shimmer', 'sui-sweep', 'sui-ticker', 'version-turn'], 'only the band and a short wait may move without end');
  for (const name of endless) {
    const frames = css.split(`@keyframes ${name} {`)[1].split('\n}')[0];
    for (const [, property] of frames.matchAll(/([\w-]+):/g)) assert.ok(['translate', 'rotate', 'scale', 'transform', 'opacity'].includes(property), `${name} changes ${property}`);
  }
});

test('a narrow pipeline says the same counts as a list', async (t) => {
  const page = await open(t, 'collect', { viewport: PHONE });
  assert.equal(await page.locator('.sui-flow-photo').first().isVisible(), false);
  for (const words of ['내려받기', '486장', '저장', '349장', '사람 없는 사진 71장'])
    await page.getByText(words).first().waitFor();
});

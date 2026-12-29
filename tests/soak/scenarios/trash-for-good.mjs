// Needs the packages of server/web: `npm ci` there.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { until } from '../world/waiting.mjs';

export const title = 'the owner chooses photos of the trash in a browser and removes them for good, while the server is killed';

export async function run({ site, app, server, account, random }) {
  const { chromium } = createRequire(new URL('../../../server/web/package.json', import.meta.url))('playwright');
  const known = new Set((await server.rows('SELECT id FROM photo_locations')).map(({ id }) => id));
  site.open(account, [['person'], ['person', 'person'], ['person']]);
  await app.finish('collect', account);
  const places = async () =>
    (await server.rows('SELECT l.id, l.file_id AS photo, l.state, p.sha256 FROM photo_locations l JOIN photos p ON p.id=l.file_id ORDER BY 1')).filter(({ id }) => !known.has(id));
  const state = async (place) => (await places()).find(({ id }) => id === place.id).state;
  const [kept, taken, ...gone] = await places();
  assert.equal(gone.length, 2, 'there are not enough photos');
  const thrown = [kept, taken, ...gone];
  for (const { photo } of thrown) await server.answers('trash', 'put', String(photo), '--last', '--yes');
  await until('all of them in the trash', 180, async () => (await places()).every((place) => place.state === 'trashed'));
  const [{ photos }] = await server.answers('trash', 'list');
  const nameOf = ({ id }) => photos.find(({ place }) => place === id).name;
  const there = async ({ sha256 }) => [...(await server.files()).values()].includes(sha256);

  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, locale: 'ko-KR', timezoneId: 'Asia/Seoul' });
    const page = await context.newPage();
    page.setDefaultTimeout(30_000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(`${server.address}/app/cleanup?view=trash`);
    await page.locator('[name=username]').fill('soak');
    await page.locator('[name=password]').fill(readFileSync(join(app.data, '..', 'server', 'private', 'admin'), 'utf8').trim());
    await page.locator('form button').click();
    const button = (name) => page.getByRole('button', { name, exact: true });
    const dialog = page.getByRole('dialog');
    const confirm = dialog.getByRole('button', { name: '아주 지우기', exact: true });
    const ask = async (files) => {
      for (const file of files) await page.getByRole('checkbox', { name: nameOf(file) }).check({ force: true });
      await button('아주 지우기').click();
      await dialog.waitFor();
    };
    const mean = async () => {
      assert.ok(await confirm.isDisabled(), 'nothing goes before the owner says that it is meant');
      await dialog.getByRole('switch').click();
      await confirm.click();
      await dialog.waitFor({ state: 'hidden' });
    };

    // While the owner is asked, one of the three goes back. That is another question: nothing goes.
    await button('아주 지울 사진 고르기').click();
    await ask([taken, ...gone]);
    await server.answers('trash', 'restore', String(taken.id));
    await until('the photo that goes back', 180, async () => (await state(taken)) === 'retained');
    await mean();
    for (const place of thrown) assert.ok(await there(place), 'a file went although the trash had changed');
    for (const place of gone) assert.equal(await state(place), 'trashed');

    // Asked once more. The dialog says what is lost, and the server dies while it works.
    await page.reload();
    await button('아주 지울 사진 고르기').click();
    await ask(gone);
    const told = await dialog.innerText();
    assert.match(told, /사진 2장을 아주 지울까요/);
    assert.match(told, /2장은 NAS에 이것뿐입니다/);
    assert.match(told, /2장은 다시 받아질 수 있습니다/);
    await mean();
    if (random() < 0.7) {
      await server.kill();
      await server.start();
    }
    await until('two files less', 180, async () => (await Promise.all(gone.map(state))).every((now) => now === 'deleted'));
    for (const place of gone) assert.ok(!(await there(place)), 'a file is still there');
    assert.ok(await there(kept), 'a file went that nobody chose');
    assert.equal(await state(kept), 'trashed');
    await until('a page that shows the one that stays', 60, async () => (await page.locator('.cln-trash li').count()) === 1);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }

  // The post still has them, so they come again, as the dialog said. So does the one in the trash.
  await app.finish('collect', account);
  await until('the photos that come again', 180, async () => {
    const now = await places();
    return thrown.every(({ photo }) => now.filter((place) => place.photo === photo && place.state === 'retained').length === 1);
  });
}

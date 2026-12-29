// Instagram asks the owner for something that the app does not know. The owner opens the page
// themselves, answers with mouse and keyboard, gives it back, and the work goes on.
import assert from 'node:assert/strict';
import { onInstagram } from '../world/hands.mjs';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'Instagram asks something, and the owner answers on the page itself';

export async function run({ site, app, account }) {
  await app.quit();
  await app.start({ open: true });
  const open = async () => {
    assert.equal((await app.run(['instagram'])).code, 0);
    return until('the page is lent', 90, async () => {
      const { run, engine } = await app.status();
      return engine.byHand === 'open' && engine.instagram === 'needed' && run.state !== 'working';
    });
  };
  // Nothing goes on: there is a page all the same, and it is Instagram's.
  await open();
  (await onInstagram(app)).close();
  assert.equal((await app.run(['instagram'])).code !== 0, true, 'it is lent already');
  assert.equal((await app.run(['instagram', '--done'])).code, 0);
  assert.equal((await app.status()).engine.byHand, undefined);

  for (const asks of ['facebook', 'codeentry', 'strange']) {
    site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
    const answered = site.answered;
    await app.collectUntil(account, 1);
    site.asks = asks;
    await app.told('check_screen', 120);
    if (asks === 'facebook') assert.deepEqual((await app.status()).run.elsewhere, { site: 'www.facebook.com', opens: true });
    await open();
    const page = await onInstagram(app);
    await until('the question is on the page', 20, () => page.evaluate(`!!document.querySelector('form')`));
    // Nothing touches the page meanwhile.
    await page.evaluate(`globalThis.mine = 'mine'`);
    await sleep(35_000);
    assert.equal(await page.evaluate('globalThis.mine'), 'mine', 'the page is still the same');
    await page.answer('123456');
    await until('Instagram has the answer', 20, () => site.answered === answered + 1);
    page.close();
    assert.equal((await app.run(['instagram', '--done'])).code, 0);
    await app.run(['wait', '--timeout', '240']);
    assert.equal((await app.status()).run.state, 'done');
  }

  // A site that the app never opens: the owner is told which one, answers in a browser of their own and goes on.
  site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  site.asks = 'unknown';
  await app.told('check_screen', 120);
  assert.deepEqual((await app.status()).run.elsewhere, { site: 'verify.example.com', opens: false });
  assert.ok(!site.asked.some(({ host }) => host.startsWith('verify.')), 'the other site was opened');
  site.asks = undefined;
  await app.finish('resume');
}

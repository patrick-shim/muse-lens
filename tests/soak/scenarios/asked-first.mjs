import assert from 'node:assert/strict';
import { onInstagram } from '../world/hands.mjs';
import { until } from '../world/waiting.mjs';

export const title = 'Instagram asks something nobody knows before the first page, and it is left alone at once';

export async function run({ site, app, account }) {
  await app.quit();
  await app.start({ open: true });
  /** The page that was asked for, where it was sent on to, and the same once more in the window for the owner. */
  const MOST = 3;
  const asksFirst = async (asks) => {
    site.asks = asks;
    const already = site.asked.length;
    const pages = () => site.asked.slice(already).filter(({ host }) => host === 'www.instagram.com');
    await app.ask(['collect', account]);
    await until('the first page', 120, async () => pages().length > 0, 100);
    await until('the word of it', 6, async () => {
      const { run, engine } = await app.status();
      return engine.instagram === 'needed' && run.state !== 'working';
    }, 200);
    // Nothing is asked again behind the owner's back.
    await new Promise((done) => setTimeout(done, 20_000));
    // The question is there to be answered, without asking for the page first.
    const page = await onInstagram(app);
    assert.equal(await page.evaluate(`!!document.querySelector('form')`), true, 'the question is on the page');
    page.close();
    assert.ok(pages().length <= MOST, `it asked for ${pages().map(({ path }) => path).join(', ')}`);
    site.asks = undefined;
  };
  for (const asks of ['strange', 'bare']) {
    site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
    await asksFirst(asks);
    await app.finish('resume');
  }

  // Work that goes on begins with a post, and a known profile with the top of its list.
  site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the work to be put aside', 60);
  for (const asks of ['strange', 'bare']) {
    await asksFirst(asks);
    await app.finish('resume');
  }
}

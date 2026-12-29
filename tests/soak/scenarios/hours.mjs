import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the hours for collecting end in the middle of a post, the app is killed meanwhile, and the next hours begin by themselves';

const DAY = 1440;
/** Minutes since midnight in Korea, where the hours are read. */
const minute = () => (Math.floor(Date.now() / 60_000) + 9 * 60) % DAY;
const clock = (at) => `${Math.floor(at / 60)}:${String(at % 60).padStart(2, '0')}`;

/** `words` begins the collection. `away` ends the app during the rest. */
export async function overTheHours({ site, app, words, away }) {
  while (minute() < 1 || minute() > DAY - 25) await sleep(20_000);
  const now = minute();
  // A rest of up to ten minutes is waited for in place. This one gives the work back.
  const again = now + 14;
  await app.ask(['hours', '--on', '--windows', `${clock(now - 1)}-${clock(now + 2)},${clock(again)}-${clock(again + 6)}`]);
  try {
    await app.ask(words);
    await app.told('hours', 240);
    const { state, until } = (await app.status()).run;
    assert.equal(state, 'waiting');
    assert.equal((Math.floor(until / 60_000) + 9 * 60) % DAY, again, 'it rests until the next hours');

    // The rest is one also after the end of the app, and Instagram is asked nothing in it.
    await sleep(5_000);
    const asked = site.asked.length;
    await away();
    await app.start();
    await app.told('hours');
    assert.equal(site.asked.length, asked, 'Instagram was asked outside of the hours');

    // Nobody presses anything.
    await app.reached(({ state }) => state === 'working', 'the next hours', 1_000);
    assert.ok(Date.now() >= until - 1_000, 'it went on before its hours');
  } finally {
    await app.ask(['hours', '--off']);
  }
}

export async function run({ site, app, account }) {
  site.open(account, Array.from({ length: 24 }, () => ['person', 'person']));
  await overTheHours({ site, app, words: ['collect', account], away: () => app.kill() });
  await app.settle(account);
}

// The day of a computer begins at a time of its own. The owner lets it begin at once, and nobody at night.
import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'nothing begins at night, also not when the owner presses, and in the morning a press begins the day at once, also of what was paused';

export async function run({ site, app, server, account, tell }) {
  site.open(account, Array.from({ length: 6 }, () => ['person']));
  try {
    await server.hour(7);
    await app.ask(['collect', account]);
    await app.told('hours', 240);
    const asked = site.asked.length;
    await assert.rejects(app.ask(['hours', '--begin-now']), /08:00|8/);
    await sleep(5_000);
    assert.equal(site.asked.length, asked, 'it collected at night');
    await app.ask(['pause']);
    await app.reached(({ state }) => state === 'paused', 'the pause');

    await server.hour(8);
    // The app hears of the other clock within a minute.
    const hours = await until('the morning', 180, async () => {
      const known = await app.ask(['hours']);
      return (known.can_begin || !known.opens_at) && known;
    }, 2_000);
    assert.equal(site.asked.length, asked, 'it went on by itself, though it was paused');
    tell(hours.can_begin ? `   it would begin at ${hours.opens_at}` : '   this computer began its day before the press');
    await app.ask(['hours', '--begin-now']);
    await app.reached(({ state }) => state === 'working', 'the day that the owner began', 120);
    assert.equal((await server.ask('hours')).begin_later?.length ?? 0, 0);
    await app.settle(account);
  } finally {
    await server.hour(12);
  }
}

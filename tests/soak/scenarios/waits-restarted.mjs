import assert from 'node:assert/strict';
import { sleep } from '../world/waiting.mjs';

export const title = 'the app is restarted or updated while it waits: every wait goes on by itself, and only what its owner paused stays paused';

const clock = (at) => `${Math.floor(at / 60)}:${String(at % 60).padStart(2, '0')}`;

export async function run({ site, app, server, account, tell }) {
  const waits = async (what, seconds = 300) => {
    await app.reached((run) => run.state === 'waiting', what, seconds);
    return (await app.status()).run;
  };
  /** Each comes as something goes away, and is over when that is back. */
  const away = {
    again: [() => void site.hidden.set(account, 'blank'), () => void site.hidden.delete(account)],
    network: [() => void (site.offline = true), () => void (site.offline = false)],
    storage: [() => server.storage.leave(), () => server.storage.comeBack()],
    server: [() => server.stop(), () => server.start()],
  };
  const fresh = () => site.open(account, [['person'], ['person', 'person'], ['person']]);
  /** The server says until when, for hours. */
  // By the clock of the server, where it is early enough in the day for this.
  const opens = server.minute() + 180;
  const limits = {
    hours: [() => app.ask(['hours', '--on', '--windows', `${clock(opens)}-${clock(opens + 60)}`]), () => app.ask(['hours', '--off'])],
    pace_day: [async () => server.opened(await server.aDay()), () => server.restedFor(25)],
    too_many_requests: [() => void (site.tooMany = true), async () => { site.tooMany = false; await server.restedFor(25, true); }],
  };
  const failed = [];
  for (const updated of [true, false]) {
    // An update is nothing that the owner did, so it goes on whatever they chose for the start.
    await app.ask(['auto-resume', updated ? 'off' : 'on']);
    const how = updated ? 'updated' : 'restarted';
    const again = async () => {
      await app.quit();
      await sleep(2_000);
      await app.start({ updated });
    };
    const state = async () => (await app.status()).run;
    const tries = async (name, act, over) => {
      try {
        tell(`   ${name}, ${how}: ${await act()}`);
      } catch (error) {
        failed.push(`${name}, ${how}: ${error.message}`);
        tell(`   ${failed.at(-1)}`);
        // It may be back already, and the others are still to be tried.
        await Promise.resolve(over()).catch(() => undefined);
        await sleep(3_000);
        await app.run(['cancel-wait']);
        await app.settle(account);
      }
    };
    const gone = async (what) => {
      fresh();
      if (what === 'again') {
        await away[what][0]();
        await app.ask(['collect', account]);
      } else {
        await app.collectUntil(account, 1);
        await away[what][0]();
      }
      return waits(what, 600);
    };
    for (const [what, [, comesBack]] of Object.entries(away))
      await tries(what, async () => {
        const { situation } = await gone(what);
        await again();
        // It is still away for a while, and says so. Nobody paused it.
        await sleep(20_000);
        const then = await state();
        assert.ok(['waiting', 'working'].includes(then.state), `it is ${then.state} after the start`);
        await comesBack();
        await app.reached((run) => run.state === 'done', 'the end', 420);
        return `${situation}, then ${then.state} ${then.situation ?? ''}, then done`;
      }, comesBack);

    for (const [what, [begins, over]] of Object.entries(limits))
      await tries(what, async () => {
        fresh();
        await begins();
        await app.ask(['collect', account]);
        const before = await waits(what);
        // After a 429 of before a day has fewer posts, which has a name of its own.
        assert.ok(before.situation.startsWith(what), before.situation);
        const asked = site.asked.length;
        await again();
        await waits(`${what} after the start`, 60);
        await sleep(20_000);
        const then = await state();
        assert.deepEqual([then.state, then.situation], ['waiting', before.situation]);
        assert.ok(Math.abs(then.until - before.until) < 90_000, 'the wait has another end');
        assert.equal(site.asked.length, asked, 'Instagram was asked during the wait');
        await over();
        // With the hours off it goes on by itself, and there is no wait to end.
        await app.run(['cancel-wait']);
        await app.finish('collect', account);
        return 'waits as long as before';
      }, over);

    for (const what of ['work', 'storage'])
      await tries(`paused, ${what}`, async () => {
        if (what === 'work') {
          fresh();
          await app.collectUntil(account, 1);
        } else await gone(what);
        await app.ask(['pause']);
        await app.reached((run) => !['working', 'waiting'].includes(run.state), 'the pause', 60);
        await again();
        if (what !== 'work') await away[what][1]();
        await sleep(45_000);
        const then = await state();
        assert.equal(then.state, 'paused');
        await app.finish('resume');
        return 'stays paused';
      }, away.storage[1]);
  }
  await app.ask(['auto-resume', 'on']);
  assert.deepEqual(failed, []);
}

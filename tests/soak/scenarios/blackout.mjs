import { sleep } from '../world/waiting.mjs';

export const title = 'the power of everything fails twice in the middle: app, server and database';

export async function run({ site, app, server, account, random }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person'], ['person', 'person']]);
  await app.collectUntil(account, 1);
  for (let time = 0; time < 2; time++) {
    await Promise.all([app.kill(), server.power.cut()]);
    await sleep(1_000 + random() * 5_000);
    await server.power.back();
    await app.start();
    if (time === 0) {
      await app.ask(['collect', account]);
      // Somewhere between the first request and the last photo.
      await sleep(random() * 25_000);
    }
  }
  await app.finish('collect', account);
}

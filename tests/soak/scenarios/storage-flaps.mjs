import { sleep } from '../world/waiting.mjs';

export const title = 'the photo storage goes away again and again';

export async function run({ site, app, server, account, random }) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person', 'person']));
  await app.collectUntil(account, 1);
  for (let time = 0; time < 8; time++) {
    await server.storage.leave();
    try {
      await sleep(1_000 + random() * 6_000);
    } finally {
      await server.storage.comeBack();
    }
    await sleep(500 + random() * 6_000);
  }
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
  const given = await server.givenUp();
  if (given.length) throw new Error(`photos were given up: ${JSON.stringify(given)}`);
}

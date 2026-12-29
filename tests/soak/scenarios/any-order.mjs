import { sleep, until } from '../world/waiting.mjs';

export const title = 'app, server, database, storage and the caption computers go off and on in any order';

const SWITCHES = 24;

export async function run({ site, app, server, captions, account, random, tell }) {
  const parts = [
    { name: 'app', off: () => app.kill(), on: () => app.start() },
    { name: 'server', off: () => server.kill(), on: () => server.switchOn() },
    { name: 'database', off: () => server.database.kill(), on: () => server.database.switchOn() },
    { name: 'storage', off: () => server.storage.leave(), on: () => server.storage.comeBack() },
    ...captions.models.map((model, i) => ({ name: `captions ${i + 1}`, off: () => model.off(), on: () => model.on() })),
  ];
  const away = new Set();
  const turn = async (part) => {
    const back = away.delete(part);
    if (!back) away.add(part);
    tell(`   ${part.name} ${back ? 'on' : 'off'}`);
    await (back ? part.on() : part.off());
  };
  const any = (some) => some[Math.floor(random() * some.length)];

  await captions.start();
  for (const model of captions.models) model.slow = 1500;
  try {
    site.open(account, Array.from({ length: 10 }, (_, i) => (i % 3 ? ['person', 'person'] : ['person', 'none', 'unsure'])));
    await app.collectUntil(account, 1);
    for (let time = 0; time < SWITCHES; time++) {
      await turn(any(parts));
      // Often the next one follows at once, sometimes the work goes on for a while.
      await sleep(random() < 0.4 ? 0 : random() * 9_000);
      if (random() < 0.15) captions.kill();
    }
    while (away.size) {
      await turn(any([...away]));
      await sleep(random() * 3_000);
    }
    await server.ready();
    await app.settle(account);
    const given = await server.givenUp();
    if (given.length) throw new Error(`photos were given up: ${JSON.stringify(given)}`);
    await captions.written(server);
  } catch (error) {
    error.message += `\nThe caption program said:\n${captions.said}`;
    throw error;
  } finally {
    for (const model of captions.models) model.slow = 150;
    await captions.stop();
  }
}

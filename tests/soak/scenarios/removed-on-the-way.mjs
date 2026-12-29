import { Road, STEPS, moves } from '../world/road.mjs';
import { until } from '../world/waiting.mjs';

export const title = 'a photo is taken out of its post while it was on its way and the app broke down: the rest of the post comes, and the work ends';

export async function run({ site, server, app, account, tell }) {
  const to = Number(new URL(server.address).port);
  const road = await Road.open({ port: to - 1, to });
  await moves(app, server, road.address);
  try {
    site.open(account, [['person']]);
    await app.finish('collect', account);
    for (const [step, path] of Object.entries(STEPS)) {
      for (const answer of [false, true]) {
        site.open(account, [['person', 'person', 'person']]);
        const [post] = site.accounts.get(account);
        // The first photo is stored by then, and the second one is on its way.
        const held = road.hold(path, { answer, after: 1 });
        await app.ask(['collect', account]);
        let met = false;
        void held.met.then(() => (met = true));
        await until(`${step} to be asked`, 600, () => met);
        await app.kill();
        held.lose();
        // Whole bytes are stored even without an answer, and a stored photo stays.
        if (!(answer && path === STEPS['its bytes'])) site.takeOut(post, 1);
        await app.start();
        await app.settle(account);
        const began = Date.now();
        await app.finish('collect', account);
        tell(`   ${step}, ${answer ? 'without its answer' : 'never there'}: the work ended ${Math.round((Date.now() - began) / 1000)}s later`);
      }
    }
    await moves(app, server, server.address);
  } finally {
    await road.close();
  }
}

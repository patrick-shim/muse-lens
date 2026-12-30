// An update while photos are on their way: of the server, of the app, and of both one after the other.
import { until } from '../world/waiting.mjs';

export async function updated({ site, server, app, captions, account }, what, next) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  if (what !== 'app') await server.update();
  if (what !== 'server') {
    await app.reached(({ state }) => state === 'working', 'the work after the update of the server');
    await app.update(next);
    // The system starts the program for captions again, by now the one of this version.
    captions.kill();
    // Nobody presses anything.
    await until('the work to go on after the update', 180, async () => ['working', 'done'].includes((await app.status()).run.state));
  }
  await app.settle(account);
  // What the earlier version saved is known to this one.
  site.open(account, [['person']]);
  await app.finish('collect', account);
  await captions.written(server);
}

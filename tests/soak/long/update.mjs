// An update while photos are on their way: of the server, of the app, and of both one after the other.
// The app is replaced as by somebody who installs it by hand, and who has the work go on afterwards.
// That its own updater gives the work back first and takes it up by itself has tests in the app.

export async function updated({ site, server, app, captions, account }, what, next) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  if (what !== 'app') await server.update();
  if (what !== 'server') {
    await app.reached(({ state }) => state === 'working', 'the work after the update of the server');
    await app.update(next);
    // The system starts the program for captions again, by now the one of this version.
    captions.kill();
    await app.reached(({ state }) => ['paused', 'waiting', 'working'].includes(state), 'the work of before the update', 60);
    if ((await app.status()).run.state === 'paused') await app.ask(['resume']);
  }
  await app.settle(account);
  // What the earlier version saved is known to this one.
  site.open(account, [['person']]);
  await app.finish('collect', account);
  await captions.written(server);
}

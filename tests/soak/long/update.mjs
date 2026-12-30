// An update while photos are on their way: of the server, of the app, and of both one after the other.
// The files of the app are exchanged here, and it is started as its updater starts it.
// `refused` is whether the server took no more work of the app of before, so that it was replaced as well.
// That the updater gives the work back first has tests in the app.

export async function updated({ site, server, app, captions, account }, what, next) {
  site.open(account, Array.from({ length: 8 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  if (what !== 'app') await server.update();
  // A server that raised its contract takes no work of the app of before, which says so and waits for its own update.
  const refused = what === 'server' && (await app.stands())?.error?.facts?.run?.situation === 'update_required';
  if (what !== 'server') await app.reached(({ state }) => state === 'working', 'the work before the update of the app');
  if (what !== 'server' || refused) {
    await app.update(next);
    // The system starts the program for captions again, by now the one of this version.
    captions.kill();
    // It goes on by itself. Versions before 0.00.72 wait for their owner, which the report tells.
    const goesOn = await app.reached(({ state }) => ['waiting', 'working', 'done'].includes(state), 'the work of before the update', 60).then(() => true, () => false);
    if (!goesOn) {
      app.hands.push('stood still after the update');
      await app.ask(['resume']);
    }
  }
  await app.settle(account);
  // What the earlier version saved is known to this one.
  site.open(account, [['person']]);
  await app.finish('collect', account);
  await captions.written(server);
  return { refused };
}

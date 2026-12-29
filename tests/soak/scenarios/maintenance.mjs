export const title = 'the owner stops all work, restarts everything and starts the work again';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 5 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  const stopped = await server.ask('maintenance', 'stop', '--wait', '--timeout', '300');
  if (stopped.state !== 'stopped') throw new Error(`the work did not stop: ${JSON.stringify(stopped)}`);
  await app.told('updating');
  // The NAS, the database and the server are restarted one after the other.
  await server.storage.leave();
  await server.stop();
  await server.database.kill();
  await server.storage.comeBack();
  await server.database.switchOn();
  await server.start();
  const still = await server.ask('maintenance', 'show');
  if (still.state !== 'stopped') throw new Error(`the restart ended the standstill: ${JSON.stringify(still)}`);
  const works = await server.ask('maintenance', 'start', '--wait', '--timeout', '300');
  if (works.state !== 'working') throw new Error(`the work did not begin: ${JSON.stringify(works)}`);
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
}

import assert from 'node:assert/strict';

export const title = 'a computer that was removed asks again with the address alone, through a power cut, a restart of the server and a refusal';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  await server.ask('computers', 'revoke', 'Soak', '--yes');
  await app.told('connection_refused');

  const { address } = await server.ask('computers', 'waiting');
  const cut = app.run(['connect', address, '--name', 'Soak']);
  const digits = await waits(server);
  await app.kill();
  await cut;
  await server.kill();
  // After a power cut the server is often there later than the app.
  await app.start();
  await new Promise((done) => setTimeout(done, 8_000));
  assert.equal((await app.status()).engine.joining.digits, undefined, 'nobody waits where nobody answers');
  await server.start();
  // It goes on asking by itself, and is there once.
  await app.asks(digits);
  await waits(server, digits);

  await server.ask('computers', 'decline', digits);
  await app.asks(undefined);

  // Whoever gives up asks nowhere any more, also after the app starts again.
  const asks = app.run(['connect', address, '--name', 'Soak']);
  await waits(server);
  await app.ask(['connect', '--stop']);
  await asks;
  await app.asks(undefined);
  assert.deepEqual((await server.ask('computers', 'waiting')).waiting, []);
  await app.kill();
  await app.start();
  await new Promise((done) => setTimeout(done, 5_000));
  assert.deepEqual((await server.ask('computers', 'waiting')).waiting, []);

  await Promise.all([
    app.ask(['connect', address, '--name', 'Soak']),
    waits(server).then((shown) => server.ask('computers', 'accept', shown, '--same', 'Soak')),
  ]);
  await app.finish('collect', account);
}

/** The number of the one computer that waits, by its own number if that is known. */
async function waits(server, known) {
  for (let left = 60; left > 0; left--) {
    const { waiting } = await server.ask('computers', 'waiting');
    if (waiting.length > 1) throw new Error(`one computer waits ${waiting.length} times`);
    if (waiting[0] && (!known || waiting[0].digits === known)) return waiting[0].digits;
    await new Promise((done) => setTimeout(done, 500));
  }
  throw new Error('no computer asks to be connected');
}

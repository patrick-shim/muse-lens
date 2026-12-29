export const title = 'the owner removes this computer on the server during a collection, and connects it again';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 1);
  // Connected again it is `Soak 2`, because the one before keeps its name.
  const { computers } = await server.ask('computers', 'list');
  const { id } = computers.find(({ connected, name }) => connected && name.startsWith('Soak'));
  await server.ask('computers', 'revoke', id, '--yes');
  await app.told('connection_refused');
  await app.connect(server);
  await app.finish('collect', account);
}

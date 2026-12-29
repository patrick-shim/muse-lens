export const title = 'the server is updated to the next version in the middle of a collection';
/** It takes the image of another version. */
export const updates = true;

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person']));
  await app.collectUntil(account, 2);
  await server.update();
  await app.settle(account);
  // What the earlier version saved is known to the new one.
  site.open(account, [['person']]);
  await app.finish('collect', account);
}

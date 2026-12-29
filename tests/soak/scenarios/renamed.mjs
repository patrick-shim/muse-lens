import assert from 'node:assert/strict';

export const title = 'a profile gets another folder during its collection, and then another name on Instagram';

export async function run({ site, app, server, random }) {
  const number = Math.floor(random() * 1e9);
  const [name, later] = [`soak_${number}`, `soak.${number}.new`];
  const folder = '새 폴더 📷 été';
  const inside = async (of) => [...(await server.files()).keys()].filter((path) => path.startsWith(`${of}/`)).length;
  await app.ask(['profiles', 'add', name, '--folder', name]);
  site.open(name, [['person'], ['person', 'person'], ['person']]);

  // What has begun ends in the folder where it began. The next collection uses the new one.
  await app.collectUntil(name, 1);
  await app.ask(['profiles', 'edit', name, '--folder', folder]);
  await app.settle(name);
  assert.equal((await inside(name)) + (await inside(folder)), 4);
  site.open(name, [['person']]);
  await app.finish('collect', name);
  assert.ok(await inside(folder) >= 1, 'new photos go to the new folder');

  // The person takes another name. The app says that nobody has the old one any more.
  const posts = site.accounts.get(name);
  site.accounts.delete(name);
  site.accounts.set(later, posts);
  site.hidden.set(name, 'gone');
  const { code } = await app.run(['collect', name, '--wait', '--timeout', '600'], { seconds: 660 });
  assert.notEqual(code, 0);
  await app.told('profile_gone');
  site.hidden.clear();

  // With the new name all goes on: the old posts are known, and only the new one is taken.
  await app.ask(['profiles', 'edit', name, '--rename', later]);
  const before = await server.files();
  site.open(later, [['person', 'person']]);
  await app.finish('collect', later);
  assert.equal((await server.files()).size, before.size + 2);
  await app.ask(['profiles', 'archive', later]);
}

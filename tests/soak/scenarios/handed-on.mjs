import assert from 'node:assert/strict';

export const title = 'the name of a profile goes to somebody else, and the owner follows the person to the new name';

export async function run({ site, app, server, random }) {
  const number = Math.floor(random() * 1e9);
  const [name, later] = [`soak_${number}`, `soak.${number}.new`];
  await app.ask(['profiles', 'add', name, '--folder', name]);
  const people = (count) => Array.from({ length: count }, () => ['person']);
  /** The person goes to another name, and somebody else takes the old one. */
  const handOn = (from, to) => {
    site.accounts.set(to, site.accounts.get(from));
    site.accounts.set(from, []);
    site.open(from, people(5));
    return site.accounts.get(from).map(({ code }) => `'${code}'`).join(',');
  };
  const askedAbout = async (from) => {
    const before = await server.files();
    const { code } = await app.run(['collect', from, '--wait', '--timeout', '600'], { seconds: 660 });
    assert.notEqual(code, 0);
    await app.told('profile_replaced');
    assert.deepEqual([...(await server.files()).keys()].sort(), [...before.keys()].sort());
  };
  const nothingOf = async (others) => assert.deepEqual(await server.rows(`SELECT shortcode FROM posts WHERE shortcode IN (${others})`), []);

  site.open(name, people(4));
  await app.finish('collect', name);
  let others = handOn(name, later);
  await askedAbout(name);
  await nothingOf(others);
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the work to be put aside', 60);

  // Under the new name only the new post is missing.
  await app.ask(['profiles', 'edit', name, '--rename', later]);
  const before = await server.files();
  site.open(later, people(1));
  await app.finish('collect', later);
  assert.equal((await server.files()).size, before.size + 1);
  await nothingOf(others);

  // The same in the middle of a collection.
  const last = `${later}er`;
  site.open(later, people(6));
  await app.collectUntil(later, 1);
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the work to be put aside', 60);
  others = handOn(later, last);
  await askedAbout(later);
  await nothingOf(others);
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the work to be put aside', 60);
  await app.ask(['profiles', 'edit', later, '--rename', last]);
  await app.finish('collect', last);
  await nothingOf(others);
  await app.ask(['profiles', 'archive', last]);
  // The books are only about those whose posts were wanted.
  for (const other of [name, later]) site.accounts.delete(other);
}

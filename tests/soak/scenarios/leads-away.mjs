import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'posts lead to other profiles, slow, empty, private or gone: none of them is a question to the owner';

export async function run({ site, app, server, account, other }) {
  const name = (kind) => `${other}_${kind}`;
  for (const kind of ['slow', 'empty', 'private', 'gone']) site.open(name(kind), kind === 'empty' ? [] : [['person']]);
  site.hidden.set(name('private'), 'private');
  site.hidden.set(name('gone'), 'gone');
  site.open(account, Array.from({ length: 8 }, () => ['person']));
  const posts = site.accounts.get(account).slice(0, 8).map(({ code }) => code);
  site.leads = new Map([
    [posts[1], { to: name('slow'), after: 8_000 }],
    [posts[3], { to: name('empty') }],
    [posts[5], { to: name('private') }],
    [posts[7], { to: name('gone') }],
  ]);
  const kept = async () => (await server.rows(`SELECT DISTINCT o.shortcode AS code FROM post_photos s JOIN posts o ON o.id=s.post_id
      JOIN photo_locations l ON l.id=s.location_id WHERE l.state='retained'`)).map(({ code }) => code).filter((code) => posts.includes(code));
  const places = [...site.leads.values()].map(({ to }) => `/${to}/`);
  await app.ask(['collect', account]);
  // Each of them is looked for in the list and left for later, and the others are saved.
  await until('the rest, with every other post saved', 300, async () => {
    const { run, engine } = await app.status();
    assert.notEqual(engine.instagram, 'needed', 'the owner was asked for something');
    return run.state === 'waiting';
  }, 300);
  assert.deepEqual((await kept()).sort(), posts.filter((code) => !site.leads.has(code)).sort());
  for (const place of places) assert.ok(site.asked.some(({ path }) => path === place), `${place} was not opened`);

  // Later their addresses are right again. Nobody collects the other profiles.
  for (const { to } of site.leads.values()) site.accounts.delete(to);
  site.leads.clear();
  await app.ask(['cancel-wait']);
  await app.finish('collect', account);
  await until('all posts', 60, async () => (await kept()).length === posts.length);
}

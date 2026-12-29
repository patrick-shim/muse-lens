import { until } from '../world/waiting.mjs';

export const title = 'a photo is taken out of a post and another one put in, while the post is half collected and the app is off';

export async function run({ site, server, app, account, random }) {
  const before = new Set(site.accounts.get(account));
  site.open(account, [['person', 'person', 'person', 'none', 'person'], ['person'], ['person', 'person', 'none', 'person']]);
  await app.ask(['collect', account]);
  // Two photos of a post are stored, and more of it are to come.
  const half = async () => {
    const rows = await server.rows(`SELECT o.shortcode AS code FROM post_photos s JOIN posts o ON o.id=s.post_id JOIN profiles p ON p.id=o.profile_id
      WHERE p.username='${account}' AND s.status='saved' GROUP BY 1 HAVING count(*)=2`);
    return site.accounts.get(account).find((post) => !before.has(post) && post.photos.length > 2 && rows.some(({ code }) => code === post.code));
  };
  const post = await until('a post that is half collected', 240, half, 50);
  await app.kill();
  // One of the two, or the one that was on its way.
  site.change(post, Math.floor(random() * 3), 'person');
  await app.start();
  await app.settle(account);
  await app.finish('collect', account);
}

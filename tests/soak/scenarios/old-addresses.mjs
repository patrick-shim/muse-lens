export const title = 'the photo addresses of an open post are out of date';

export async function run({ site, app, account }) {
  site.open(account, [['person'], ['person', 'none', 'person'], ['person']]);
  const [, post] = site.accounts.get(account);
  site.old.add(post.code);
  // Nobody has to look at Instagram for that, and nothing is left out.
  await app.finish('collect', account);
  if (site.old.size) throw new Error('The page with the old addresses was never opened.');
  const { code } = post;
  const looked = site.asked.filter(({ path }) => path.includes(`/p/${code}`)).length;
  if (looked < 2) throw new Error(`The post was opened ${looked} times.`);
}

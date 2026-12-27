export const title = 'one collection from the first post to the last';

export async function run({ site, app, account }) {
  site.open(account, [['person'], ['person', 'none', 'person'], ['none'], ['unsure', 'person']]);
  await app.finish('collect', account);
}

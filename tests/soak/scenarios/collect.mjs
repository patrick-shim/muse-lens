export const title = 'one collection from the first post to the last, and one more for what is new behind a pinned post';

export async function run({ site, app, account }) {
  site.open(account, [['person'], ['person', 'none', 'person'], ['none'], ['unsure', 'person']]);
  // The oldest one stands first, as its owner wants it.
  site.pinned.add(site.accounts.get(account)[3].code);
  await app.finish('collect', account);
  // What is new stands behind it.
  site.open(account, [['person'], ['person', 'person']]);
  await app.finish('collect', account);
}

export const title = 'Instagram shows a photo that it does not hand out for a while';

export async function run({ site, app, account }) {
  site.open(account, [['person'], ['person', 'person'], ['person']]);
  const [, middle] = site.accounts.get(account);
  site.gone.add(middle.photos[1].id);
  // However the app ends this, the other posts are safe and the photo comes with a later look.
  await app.run(['collect', account, '--wait', '--timeout', '900'], { seconds: 960 });
  site.gone.clear();
  await app.finish('collect', account);
}

import { until } from '../world/waiting.mjs';

export const title = 'the network changes while a post is opened and only its photo is missing: the post is left for later, not passed over';

export async function run({ site, app, account }) {
  site.open(account, [['person', 'person'], ['person'], ['person', 'none']]);
  const { code, photos: [{ id }] } = site.accounts.get(account)[1];
  site.cut.add(id);
  await app.ask(['collect', account]);
  const opened = () => site.asked.findIndex(({ path }) => path.includes(`/p/${code}`));
  await until('the post', 120, () => opened() >= 0);
  // It is given up once another one is opened after it, or once the run is over.
  await until('the end of the post', 180, async () =>
    site.asked.slice(opened()).some(({ path }) => path.startsWith('/p/') && !path.includes(code)) || (await app.status()).run.state !== 'working');
  site.cut.clear();
  // The app looks again by itself, after some minutes. The owner does not wait for that.
  await app.told('again', 180);
  await app.finish('resume');
}

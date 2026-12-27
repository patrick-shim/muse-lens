export const title = 'the photos are looked through while more of them come';

/** All photos as the gallery lists them, newest first. */
async function look(server) {
  const pages = await server.answers('photos', '--pages', '1000');
  const photos = pages.flatMap((page) => page.photos);
  const ids = photos.map((photo) => photo.file_id);
  if (new Set(ids).size !== ids.length) throw new Error('the gallery shows a photo twice');
  if (ids.some((id, i) => i && id > ids[i - 1])) throw new Error('the gallery is not in order');
  return photos;
}

export async function run({ site, server, app, account }) {
  const before = (await look(server)).length;
  site.open(account, [['person'], ['person', 'person'], ['none'], ['person', 'unsure']]);
  await app.collectUntil(account, 1);
  let seen = before;
  while ((await app.status()).run.state === 'working') {
    const now = (await look(server)).length;
    if (now < seen) throw new Error(`the gallery went from ${seen} photos to ${now}`);
    seen = now;
  }
  await app.settle(account);
  const shown = new Set((await look(server)).map((photo) => photo.file_id));
  const kept = await server.rows(`SELECT DISTINCT file_id AS id FROM photo_locations WHERE state='retained'`);
  const missing = kept.filter(({ id }) => !shown.has(id));
  if (missing.length || shown.size !== kept.length) throw new Error(`the gallery shows ${shown.size} of ${kept.length} photos`);
}

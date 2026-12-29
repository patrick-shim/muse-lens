import assert from 'node:assert/strict';
import { until } from '../world/waiting.mjs';

export const title = 'photos go to the trash and back while the server is killed and more photos come';

export async function run({ site, app, server, account, random }) {
  const places = (state) => server.rows(`SELECT l.id AS place, l.file_id AS photo FROM photo_locations l WHERE l.state='${state}' ORDER BY 1`);
  const trashed = async (place) => (await places('trashed')).some((row) => row.place === place);
  const old = new Set((await places('retained')).map(({ place }) => place));
  site.open(account, [['person'], ['person', 'person']]);
  await app.finish('collect', account);
  const [away, back] = (await places('retained')).filter(({ place }) => !old.has(place));
  assert.ok(back, 'there are not enough photos');

  // Each is the only file of its photo. The server dies while it moves them.
  await server.answers('trash', 'put', String(away.photo), '--last', '--yes');
  await server.answers('trash', 'put', String(back.photo), '--last', '--yes');
  await server.kill();
  await server.start();
  await until('both photos in the trash', 180, async () => await trashed(away.place) && await trashed(back.place));

  // A photo that is only in the trash is not in the archive, so both come again.
  site.open(account, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.settle(account);
  await app.finish('collect', account);
  const again = async (photo) => (await places('retained')).filter((row) => row.photo === photo);
  assert.equal((await again(away.photo)).length, 1, 'the first photo came once more');
  assert.equal((await again(back.photo)).length, 1, 'the second photo came once more');

  // Taken back it is there twice, which the owner is shown, and one of the two goes again.
  await server.answers('trash', 'restore', String(back.place));
  if (random() < 0.5) {
    await server.kill();
    await server.start();
  }
  await until('the photo that goes back', 180, async () => (await again(back.photo)).length === 2);
  const [page] = await server.answers('duplicates', 'same');
  const twice = page.photos.find(({ id }) => id === back.photo);
  assert.equal(twice?.copies.length, 2, 'the owner sees both files');
  await server.answers('duplicates', 'keep-one', String(back.photo), String(back.place), '--yes');
  await until('one file less', 180, async () => (await again(back.photo)).length === 1);
  // The posts follow the file that stays.
  await app.finish('collect', account);
}

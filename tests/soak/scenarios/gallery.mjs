import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { until } from '../world/waiting.mjs';

export const title = 'the owner writes a caption in the gallery, asks for a new one, and still sees a photo that is not in the archive';

export async function run({ site, app, server, captions, account }) {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-gallery-'));
  const gallery = (...words) => server.ask('gallery', ...words);
  // The gateway leaves what the server says about its pages as it is.
  const allowed = (await server.page('/app/phone.js')).headers.get('content-security-policy');
  assert.match(allowed, /worker-src 'self'; manifest-src 'self'/);
  await captions.start();
  try {
    const today = async () => (await gallery('list', '--view', 'today')).photos;
    // Other scenarios may have run before, on the same day.
    const known = new Set((await today()).map((photo) => photo.id));
    site.open(account, [['person'], ['person']]);
    await app.finish('collect', account);
    await captions.written(server);
    const saved = Date.now();
    const photos = (await today()).filter((photo) => !known.has(photo.id));
    assert.equal(photos.length, 2);
    const [{ id }] = photos;

    // The text of the owner counts until they choose another one.
    const mine = 'my own words for this photo';
    captions.byOwner.add(id);
    assert.equal((await gallery('caption', 'set', String(id), mine)).caption.text, mine);
    assert.ok((await gallery('caption', 'length', mine)).tokens > 0);
    const before = captions.asked;
    await gallery('caption', 'rewrite', String(id));
    await until('a new caption', 300, async () => (await gallery('show', String(id))).offered);
    assert.ok(captions.asked > before);
    const shown = await gallery('show', String(id));
    assert.equal(shown.caption.text, mine);
    const now = await gallery('caption', 'choose', String(id), String(shown.offered.id));
    assert.deepEqual([now.caption.id, now.offered], [shown.offered.id, undefined]);

    // Nobody looked at it before it was taken away. The server had made the small picture by itself.
    // An earlier scenario may have had some too: only one after these photos counts.
    await until('the small pictures', 180, async () => (await server.lines()).some(({ event, timestamp }) => event === 'thumbnails_ready' && Date.parse(timestamp) > saved));
    const [{ folder: person, name }] = now.places;
    const [here, away] = [`${person}/${name}`, `${person}/away-${name}`];
    await server.byHand('mv', here, away);
    const file = join(folder, 'small.jpg');
    await gallery('save', String(id), file, '--size', '400');
    assert.equal(readFileSync(file).subarray(0, 2).toString('hex'), 'ffd8');
    await server.byHand('mv', away, here);
  } finally {
    await captions.stop();
    rmSync(folder, { recursive: true, force: true });
  }
}

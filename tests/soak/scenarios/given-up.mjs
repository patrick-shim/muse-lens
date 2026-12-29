import assert from 'node:assert/strict';
import { Road, STEPS, moves } from '../world/road.mjs';
import { until } from '../world/waiting.mjs';

export const title = 'given up for good while a photo was on its way, and begun again with another file of it';

export async function run({ site, server, app, account, other, random }) {
  const to = Number(new URL(server.address).port);
  const road = await Road.open({ port: to - 1, to });
  await moves(app, server, road.address);
  try {
    site.open(account, [['person'], ['person', 'person', 'none'], ['person']]);
    await app.collectUntil(account, 1);
    // However fast the computer is, this photo does not get further.
    const steps = Object.values(STEPS);
    const held = road.hold(steps[Math.floor(random() * steps.length)]);
    let met = false;
    void held.met.then(() => (met = true));
    await until('a photo on its way', 600, () => met, 20);
    await app.kill();
    held.lose();
    // The server has looked for it, and waits for bytes that nobody sends.
    const left = await server.rows(`SELECT o.shortcode AS code, s.slide_index AS slide FROM receipts r
      JOIN jobs j ON j.id=r.job_id JOIN post_photos s ON s.id=r.asset_id JOIN posts o ON o.id=s.post_id JOIN profiles p ON p.id=o.profile_id
      WHERE r.kind='asset' AND p.username='${account}' AND r.state IN ('awaiting_analysis','awaiting_upload')
        AND j.state IN ('queued','leased','running')`);
    assert.equal(left.length, 1);
    for (const { code, slide } of left) site.redone.add(`${code}_${slide}`);
    await server.gaveUp(account);
    await app.start();
    const offer = (...kinds) => until('the offer to begin again', 60, async () => {
      const { unfinished } = (await app.status()).engine;
      return kinds.some((kind) => unfinished?.[kind]) && unfinished;
    });
    // A request may have been cut as well. To go on settles it, and shows that the work has ended.
    if ((await offer('canRetry', 'canResume')).canResume) {
      await app.run(['resume', '--wait']);
      // The app asks the server a moment later what is left of it.
      await offer('canRetry');
    }
    // The owner takes the offer, or puts it aside for now and asks for the profile later.
    if (random() < 0.5) await app.finish('retry');
    else {
      await app.ask(['stop']);
      site.open(other, [['person']]);
      await app.finish('collect', other);
      await app.finish('collect', account);
    }
    await moves(app, server, server.address);
  } finally {
    await road.close();
  }
}

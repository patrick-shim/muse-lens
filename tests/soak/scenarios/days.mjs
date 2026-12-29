import assert from 'node:assert/strict';

export const title = 'the app stays open for many collections and holds no more memory, files or listeners after them';

/** The first collection opens what stays open. More of them, as `MUSELENS_SOAK_ROUNDS=20`, are for a night. */
const ROUNDS = Number(process.env['MUSELENS_SOAK_ROUNDS'] ?? 3);
/** Beyond what one collection of the same size leaves for a moment. */
const MORE = { heap: 2, files: 6, nodes: 60, listeners: 60 };

export async function run({ site, app, server, account, captions, tell }) {
  await app.quit();
  await app.start({ open: true });
  await captions.start();
  try {
    let first;
    for (let round = 0; round < ROUNDS; round++) {
      // Quiet days went by, or Instagram's rest of before makes every round slower.
      await server.restedFor(25, true);
      site.open(account, Array.from({ length: 4 }, () => Array.from({ length: 10 }, () => 'person')));
      await app.finish('collect', account);
      await captions.written(server);
      const now = await app.inside();
      tell(`round ${round + 1}: ${await app.memory()} MiB in all, ${JSON.stringify(now)}`);
      first ??= now;
      for (const [part, held] of Object.entries(first))
        for (const [what, most] of Object.entries(MORE))
          if (held[what] !== undefined && now[part])
            assert.ok(now[part][what] <= held[what] + most, `${part} holds ${now[part][what]} ${what} after round ${round + 1} and held ${held[what]} after the first`);
    }
  } finally {
    await captions.stop();
  }
}

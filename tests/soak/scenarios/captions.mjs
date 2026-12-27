import { sleep, until } from '../world/waiting.mjs';

export const title = 'every photo gets one caption, whatever goes away meanwhile';

export async function run({ site, server, app, captions, account, random }) {
  const { model } = captions;
  const missing = async () =>
    Number((await server.rows(`SELECT count(*) AS n FROM photos p WHERE p.current_caption_id IS NULL
      AND EXISTS (SELECT FROM photo_locations l WHERE l.file_id=p.id AND l.state='retained')`))[0].n);
  // A photo that failed is tried again after seven minutes.
  const written = (what) => until(`the captions ${what}`, 900, async () => (await missing()) === 0, 2000);
  await captions.start();
  try {
    site.open(account, [['person'], ['person', 'none'], ['person']]);
    await app.finish('collect', account);
    await written('of new photos');
    const { computers } = await app.ask(['captions', 'show']);
    if (!computers.some(({ address }) => address === model.address)) throw new Error(`the app does not show the computer: ${JSON.stringify(computers)}`);

    // An answer of no use is tried in another way. The computer sleeps, the server goes away, and
    // the program ends in the middle of a photo.
    model.useless = 1;
    model.slow = 3000;
    site.open(account, [['person', 'person'], ['person', 'person'], ['unsure']]);
    const before = model.asked;
    await app.ask(['collect', account]);
    await until('a photo at the model', 300, () => model.asked > before);
    await model.off();
    await sleep(2_000 + random() * 5_000);
    await model.on();
    await until('the model to be asked again', 180, () => model.asked > before + 1);
    captions.kill();
    await server.stop();
    await sleep(2_000 + random() * 10_000);
    await server.start();
    await app.settle(account);
    await written('after all came back');
    const twice = await server.rows('SELECT file_id FROM captions GROUP BY file_id HAVING count(*)>1');
    if (twice.length) throw new Error(`${twice.length} photos got more than one caption`);
  } catch (error) {
    error.message += `\nThe caption program said:\n${captions.said}`;
    throw error;
  } finally {
    model.slow = 150;
    await captions.stop();
  }
}

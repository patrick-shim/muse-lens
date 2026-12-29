import { sleep, until } from '../world/waiting.mjs';

export const title = 'every photo gets one caption, whatever goes away meanwhile';

export async function run({ site, server, app, captions, account, random }) {
  const { model } = captions;
  await captions.start();
  try {
    site.open(account, [['person'], ['person', 'none'], ['person']]);
    await app.finish('collect', account);
    await captions.written(server);
    const { computers } = await app.ask(['captions', 'show']);
    if (!computers.some(({ address }) => address === model.address)) throw new Error(`the app does not show the computer: ${JSON.stringify(computers)}`);

    // An answer of no use is tried in another way. The computer sleeps, the server goes away, and
    // the program ends in the middle of a photo.
    model.useless = 1;
    model.slow = 3000;
    site.open(account, [['person', 'person'], ['person', 'person'], ['unsure']]);
    const before = captions.asked;
    await app.ask(['collect', account]);
    await until('a photo at the model', 300, () => captions.asked > before);
    // The other one would go on without it.
    await Promise.all(captions.models.map((one) => one.off()));
    await sleep(2_000 + random() * 5_000);
    await Promise.all(captions.models.map((one) => one.on()));
    await until('the model to be asked again', 180, () => captions.asked > before + 1);
    captions.kill();
    await server.stop();
    await sleep(2_000 + random() * 10_000);
    await server.start();
    await app.settle(account);
    await captions.written(server);
  } catch (error) {
    error.message += `\nThe caption program said:\n${captions.said}`;
    throw error;
  } finally {
    model.slow = 150;
    await captions.stop();
  }
}

import { sleep } from '../world/waiting.mjs';

export const title = 'pause, go on and stop pressed quickly one after the other, and the last one counts';

export async function run({ site, app, account, random, tell }) {
  for (let round = 0; round < 8; round++) {
    site.open(account, [['person', 'person'], ['person'], ['none']]);
    await app.ask(['collect', account]);
    await sleep(random() * 6_000);
    const goesOn = round % 2 === 0;
    const pressed = ['pause', 'resume', 'pause', 'resume', 'pause', 'resume', 'pause', ...(goesOn ? ['resume'] : [])];
    const answers = [];
    // A hand waits for no answer.
    for (const button of pressed) {
      answers.push(app.run([button]));
      await sleep(random() * 500);
    }
    await Promise.all(answers);
    if (goesOn) await app.reached(({ state }) => ['working', 'waiting', 'done'].includes(state), 'the work, as the last button was to go on', 60);
    else await stays(app, 'paused');
    tell(`   round ${round + 1}: ${goesOn ? 'goes on' : 'is paused'}`);
    // The server may still end the run of an app that was gone, and the new one waits for that.
    if (round % 4 === 3) {
      await app.collectUntil(account, 1);
      await app.kill();
      await app.start();
      await app.reached(({ state }) => ['working', 'waiting'].includes(state), 'the work, which goes on by itself', 60);
      await sleep(random() * 12_000);
      const { run } = await app.status();
      tell(`   round ${round + 1}: after a new start it is ${run.state}, ${run.situation ?? run.step}`);
    }
    const { code, answers: [said] } = await app.run(['stop']);
    // Everything may have been taken before the hand was there.
    if (said?.error?.code === 'nothing_to_do' && (await app.status()).run.state === 'done') continue;
    if (code !== 0) throw new Error(`the stop was refused: ${JSON.stringify(said)}`);
    await stays(app, 'idle');
  }
  // What goes on has the list of before. The posts since then are for the next work.
  await app.finish('collect', account);
  await app.finish('collect', account);
}
async function stays(app, state) {
  await app.reached((run) => run.state === state, state, 60);
  await sleep(4_000);
  const { run } = await app.status();
  if (run.state !== state) throw new Error(`it is ${run.state} a moment after it was ${state}`);
}

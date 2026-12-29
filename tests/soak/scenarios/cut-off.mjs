import { Road, moves } from '../world/road.mjs';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'stopped for another profile while any one request was on its way, and it never got there or its answer never came back';

/** What a collection asks of the server, in the order in which it does. The few that it asks only
 *  when something is wrong are in `REQUESTS` of the journal, and tested there. */
const REQUESTS = {
  'agent.heartbeat': /\/agents\/[^/]+\/heartbeat$/,
  'job.claim': /\/jobs\/claim$/,
  'job.heartbeat': /\/jobs\/[^/]+\/heartbeat$/,
  'job.discoveries': /\/discoveries$/,
  'post.inspect': /\/posts\/[^/]+\/inspect$/,
  'post.resume': /\/posts\/[^/]+\/resume$/,
  'asset.preflight': /\/assets\/preflight$/,
  'asset.analysis': /\/analysis$/,
  'upload.initialize': /\/uploads\/init$/,
  'upload.content': /\/uploads\/[^/]+\/content$/,
  'post.seal': /\/posts\/[^/]+\/seal$/,
  'job.browser_seal': /\/complete$/,
  'job.release': /\/release$/,
};

export async function run({ site, server, app, account, other, random, tell }) {
  const to = Number(new URL(server.address).port);
  const road = await Road.open({ port: to - 1, to });
  await moves(app, server, road.address);
  try {
    let [now, next] = [account, other];
    // The wrong profile was chosen, and it is stopped at once.
    for (let hurry = 0; hurry < 12; hurry++) {
      await app.ask(['collect', now]);
      await sleep(hurry * 70);
      await app.ask(['stop']);
      await begins(app, next, `a stop after ${hurry * 70} ms`);
      await stands(app);
      [now, next] = [next, now];
    }
    const lost = Object.entries(REQUESTS).map(([name, path]) => ({ name, path, answer: random() < 0.5 }));
    for (const { name, path, answer } of [...lost, ...lost.map((each) => ({ ...each, answer: !each.answer }))]) {
      site.open(now, [['person', 'none']]);
      const began = Date.now();
      const held = road.hold(path, { answer });
      const claimed = road.granted(REQUESTS['job.claim']);
      // Work that was cut off the last time goes on here, and first settles what became of that.
      await app.ask(['collect', now]);
      if (name === 'job.release') {
        // Only work that the server gave out can be given back. The app shows a list that it kept before that.
        await within(claimed, 600, 'job.claim');
        await sleep(500 + random() * 2_500);
      } else await asks(app, site, now, held, name);
      const stopped = app.ask(['stop']);
      if (name === 'job.release') await within(held.met, 60, name);
      await sleep(1_000);
      held.lose();
      await stopped;
      // This is what the owner does next, and it always has to be possible.
      const gone = Date.now();
      await begins(app, next, `a stop during ${name}`);
      tell(`   ${name}: ${answer ? 'its answer' : 'it'} was lost after ${Math.round((gone - began) / 1000)}s, another profile began ${Math.round((Date.now() - gone) / 1000)}s later`);
      await stands(app);
      [now, next] = [next, now];
    }
    // What goes on has the list of before. The posts since then are for the next work.
    for (const each of [other, account, other, account]) await app.finish('collect', each);
    await moves(app, server, server.address);
  } finally {
    await road.close();
  }
}
/** Work whose list is of before ends without the new post, and is then begun again. */
async function asks(app, site, account, held, name) {
  let met = false;
  void held.met.then(() => (met = true));
  // The app may rest on the way, to protect the account.
  await until(`${name} to be asked`, 600, async () => {
    if (met) return true;
    if ((await app.status()).run?.state !== 'done') return false;
    site.open(account, [['person', 'none']]);
    await app.ask(['collect', account]);
    return false;
  });
}
const begins = (app, account, after) => until(`${account} after ${after}`, 60, async () => (await app.run(['collect', account])).code === 0);
async function stands(app) {
  await app.ask(['stop']);
  await app.reached((run) => run.state === 'idle', 'the end of it', 60);
}
function within(promise, seconds, what) {
  let timer;
  return Promise.race([promise, new Promise((_, failed) => (timer = setTimeout(() => failed(new Error(`${what} was not asked within ${seconds} seconds`)), seconds * 1000)))]).finally(() => clearTimeout(timer));
}

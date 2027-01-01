// The server draws the profiles, and each computer collects one visit from the one whose turn it is.
// Whatever ends the app or the server in between, a profile goes on with the work it had.
import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'the server draws whom each computer collects from, never the same for two, and begun work goes on at the next turn of its profile';

export async function run({ site, app, another, server, accounts, tell }) {
  // The server knows the pace of the computer only once that asked for something.
  site.open(accounts[0], [['person']]);
  await app.finish('collect', accounts[0]);
  const known = new Set((await server.rows('SELECT id FROM jobs')).map(({ id }) => id));
  const jobs = async () => (await server.rows(`SELECT r.username AS profile, j.id, j.state, 
      (SELECT count(*)::int FROM job_posts s WHERE s.job_id=j.id AND s.carousel_complete) AS posts FROM jobs j
    JOIN profiles r ON r.id=j.profile_id ORDER BY j.created_at`)).filter(({ id }) => !known.has(id));
  const fives = async () => (await server.ask('rota')).computers;
  const publish = (posts) => accounts.forEach((account) => site.open(account, Array.from({ length: posts }, () => ['person'])));
  const why = (error) => async () => { throw new Error(`${error.message}: ${JSON.stringify([(await app.status()).run, await fives(), await jobs()])}`); };
  const comes = (what, seconds, look) => until(what, seconds, look, 2_000).catch((error) => why(error)());
  const collected = async () => {
    const all = await jobs();
    return accounts.every((account) => all.some(({ profile, state }) => profile === account && state === 'succeeded'));
  };

  // A run over all of before this waits for the long rest, with the work of the profile it is at.
  publish(4);
  await server.sinceTheRest(49);
  await app.ask(['collect', '--all']);
  await comes('the rest of the run over all', 300, async () => { const { run } = await app.status(); return run.state === 'waiting' && run.situation === 'rest'; });
  const old = (await jobs()).find(({ posts, state }) => posts > 0 && state !== 'succeeded');
  await server.ask('rota', 'on');
  await comes('a visit instead of it', 180, async () => (await fives()).some(({ five }) => five.length) && (await app.status()).run.profile);
  tell(`   the run over all made way, with work of ${old?.profile} begun`);
  await app.quit();
  await server.restedFor(3);
  await app.start();
  await comes('the first visit', 300, async () => { const { run } = await app.status(); return run.state === 'working' && run.postsDone >= 1 && run.postsDone < run.postsTotal; });
  const first = (await app.status()).run.profile;
  tell(`   ${first} has its turn`);
  await app.kill();
  await app.start();
  await comes('the same visit again', 300, async () => { const { run } = await app.status(); return run.profile === first && run.postsDone >= 1; });
  await server.kill();
  await sleep(5_000);
  await server.start();
  await comes('a visit of each', 1500, collected);
  const ofFirst = (await jobs()).filter(({ profile }) => profile === first);
// The work of the run over all gives way to the visit, and what it had collected is not collected again.
  assert.equal(ofFirst.reduce((all, { posts }) => all + posts, 0), 4, `its work was begun anew: ${JSON.stringify(ofFirst)}`);
  tell('   each had its visit, and nobody pressed anything');

  // The long rest comes in the middle of a visit. The next profile has its turn, and waits as long.
  await app.ask(['pause']);
  await app.reached((run) => run.state !== 'working', 'the pause');
  const asks = site.asked.length;
  await sleep(40_000);
  assert.equal(site.asked.length, asks, 'it collected while it was paused');
  publish(5);
  await server.sinceTheRest(48);
  // One that the pause met takes nothing that was published since it began. Its profile has had its look then.
  for (const { id, state } of await jobs()) if (state === 'succeeded') known.add(id);
  await app.ask(['resume']);
  await comes('the long rest', 600, async () => { const { run } = await app.status(); return run.state === 'waiting' && run.situation === 'rest'; });
  // A visit that begins anew cancels the one that the pause met.
  const begun = (await jobs()).findLast(({ state }) => !['succeeded', 'cancelled'].includes(state));
  assert.ok(begun, `nobody rests with its work: ${JSON.stringify(await jobs())}`);
  // When the three had their turns they are drawn again, and the same one may come first: then with nothing done yet.
  await comes('the turn of the next', 120, async () => { const { run } = await app.status(); return run.state === 'waiting' && run.situation === 'rest' && (run.profile !== begun.profile || !run.postsDone); });
  tell(`   ${begun.profile} rests with its work, and the next one waits`);
  const quiet = site.asked.length;
  await app.quit();
  await server.stop();
  await server.start();
  await app.start();
  await sleep(30_000);
  assert.equal(site.asked.length, quiet, 'something was asked in the rest');

  // Another computer gets none of these, and both bring all to their end.
  const second = await another();
  for (const name of ['soak_four', 'soak_five', 'soak_six', 'soak_seven']) {
    await app.ask(['profiles', 'add', name, '--folder', name]);
    site.open(name, [['person']]);
  }
  await sleep(25_000);
  await second.ask(['collect', '--all']);
  await comes('the profiles of both', 120, async () => (await fives()).filter(({ five }) => five.length).length === 2);
  const shared = (await fives()).flatMap(({ five }) => five.map(({ username }) => username));
  assert.equal(new Set(shared).size, shared.length, `two computers have the same: ${JSON.stringify(await fives())}`);
  await server.restedFor(3);
  for (const each of [app, second]) {
    await each.quit();
    await each.start();
  }
  await comes('all of them again', 1800, collected);
  const same = (await jobs()).filter(({ id }) => id === begun.id);
  assert.equal(same[0]?.state, 'succeeded', `the work that rested was not brought to its end: ${JSON.stringify([begun, await jobs()])}`);

  // Nothing is new any more: each is looked at once more at most, and then nobody has a turn.
  await comes('the end of all turns', 900, async () => (await fives()).every(({ turn }) => !turn));
  const all = site.asked.length;
  await sleep(90_000);
  assert.equal(site.asked.length, all, 'profiles without new posts are looked at again and again');
  tell('   all is collected, and nobody looks again today');

  await app.ask(['stop']);
  await second.ask(['stop']);
  await sleep(5_000);
  const over = site.asked.length;
  await sleep(70_000);
  assert.equal(site.asked.length, over, 'it collected after it was stopped');
  await server.ask('rota', 'off');
}

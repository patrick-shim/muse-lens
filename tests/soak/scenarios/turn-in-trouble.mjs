// One visit in the middle of which everything breaks down that leaves a turn where it is.
import assert from 'node:assert/strict';
import { fives, goesOn, openings, turnOf, visits } from '../world/turns.mjs';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'the turn of a profile goes on after every trouble: no network, no storage, another start of everything, the night and a 429';

const clock = (at) => `${Math.floor(at / 60)}:${String(at % 60).padStart(2, '0')}`;
const POSTS = 36;

export async function run({ site, app, server, accounts, tell }) {
  // The server knows the pace of the computer only once that asked for something.
  site.open(accounts[0], [['person']]);
  await app.finish('collect', accounts[0]);
  const known = new Set((await server.rows('SELECT id FROM jobs')).map(({ id }) => id));
  accounts.forEach((account) => site.open(account, Array.from({ length: POSTS }, () => ['person'])));
  const hurry = () => server.ask('dev-mode', 'on', '--yes');
  const began = site.asked.length;
  await hurry();
  // An app that is open hears of it only after some minutes, and collects as before until then.
  await app.quit();
  await server.ask('rota', 'on');
  await app.start();
  await app.ask(['collect', '--all']);
  const turn = await until('the first turn', 600, () => turnOf(server, 'Soak'), 1_000);
  const name = turn.username;
  const on = (what, seconds) => goesOn({ app, server, name, what, seconds });
  await on('the visit');
  tell(`   ${name} has its turn`);

  site.offline = true;
  await sleep(25_000);
  site.offline = false;
  await on('the way to the site is back');

  await server.storage.leave();
  await sleep(40_000);
  await server.storage.comeBack();
  await on('the storage is back');

  // As for an update of the server, and then the computer is restarted while the server is away.
  await server.stop();
  await sleep(5_000);
  await app.kill();
  await app.start();
  await sleep(10_000);
  await server.start();
  await on('the server and the app are back');
  await app.killEngine();
  await on('the engine is back');
  tell('   network, storage, server, app and engine are back');

  // The night. The app is closed meanwhile.
  await server.ask('dev-mode', 'off');
  const now = server.minute();
  await app.ask(['hours', '--on', '--windows', `${clock(now - 2)}-${clock(now)},${clock(now + 60)}-${clock(now + 90)}`]);
  await app.told('hours', 240);
  const quiet = site.asked.length;
  await app.quit();
  await app.start();
  await app.told('hours', 120);
  await sleep(70_000);
  assert.equal(site.asked.length, quiet, 'something was asked at night');
  assert.equal((await turnOf(server, 'Soak')).number, turn.number, 'the night ended the turn');
  await app.ask(['hours', '--off']);
  await hurry();
  await on('the morning');
  tell('   the night is over');

  // A 429, and the hours of rest after it.
  site.tooMany = true;
  await app.told('too_many_requests', 240);
  site.tooMany = false;
  const refused = site.asked.length;
  await app.kill();
  await app.start();
  await app.told('too_many_requests', 120);
  await sleep(70_000);
  assert.equal(site.asked.length, refused, 'something was asked in the rest after a 429');
  assert.equal((await turnOf(server, 'Soak')).number, turn.number, 'a 429 ended the turn');
  await app.quit();
  await server.restedFor(25, true);
  await hurry();
  await app.start();
  await on('the day after the 429');
  tell('   the rest after the 429 is over');

  await until('the end of the visit', 900, async () => (await turnOf(server, 'Soak')).number !== turn.number, 1_000);
  const its = (await visits(server, name)).filter(({ id }) => !known.has(id));
  assert.deepEqual(its.map(({ took }) => took), [POSTS], `it was begun anew: ${JSON.stringify(its)}`);
  const codes = new Set(site.accounts.get(name).map(({ code }) => code));
  const times = [...openings(site, began)].filter(([code]) => codes.has(code));
  const again = times.reduce((all, [, each]) => all + each - 1, 0);
  tell(`   ${times.length} posts, ${again} opened once more, and then ${JSON.stringify((await fives(server))[0].five)}`);
  // Each trouble can only hit the post that was open.
  assert.ok(again <= 8, `opened again: ${JSON.stringify(times.filter(([, each]) => each > 1))}`);

  await until('a visit of each', 1_800, async () => {
    const done = await server.rows("SELECT DISTINCT r.username FROM jobs j JOIN profiles r ON r.id=j.profile_id WHERE j.state='succeeded' AND j.created_at > (SELECT max(created_at) FROM jobs WHERE id='" + its[0].id + "')");
    await server.sinceTheRest(0);
    return done.length >= accounts.length - 1;
  }, 5_000);
  await app.ask(['stop']);
  await server.ask('rota', 'off');
}

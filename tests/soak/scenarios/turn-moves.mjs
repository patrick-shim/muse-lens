// The five of a computer change under it: a profile is switched off, gets another name, or the
// computer itself is gone for good and another one takes over what it had begun.
import assert from 'node:assert/strict';
import { fives, goesOn, openings, turnOf, visits } from '../world/turns.mjs';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'a profile is switched off and another one renamed in the middle of the turns, and a computer that is gone leaves its profiles to another one after three days';

const POSTS = 10;

export async function run({ site, app, another, server, random, tell }) {
  // It joins while the profiles are on with which it signs in.
  const second = await another();
  await second.quit();
  const number = Math.floor(random() * 1e9);
  const names = ['a', 'b', 'c', 'd', 'e', 'f'].map((letter) => `soak_${letter}${number}`);
  const all = (await app.ask(['profiles', 'list'])).profiles ?? [];
  const others = all.map(({ username }) => username);
  // Only these take part.
  for (const name of others) await app.run(['profiles', 'pause', name]);
  for (const name of names) {
    await app.ask(['profiles', 'add', name, '--folder', name]);
    site.open(name, Array.from({ length: POSTS }, () => ['person']));
  }
  const took = (name) => visits(server, name);
  const began = site.asked.length;
  const hurry = () => server.ask('dev-mode', 'on', '--yes');
  // An open app hears only after minutes that the server draws, and would collect from all at once.
  await app.quit();
  await hurry();
  await server.ask('rota', 'on');
  await app.start();
  await app.ask(['collect', '--all']);
  await until('the first turn', 600, () => turnOf(server, 'Soak'), 1_000);
  // The other computer gets the one that is left over, and is gone in the middle of it.
  await second.start();
  await second.ask(['collect', '--all']);
  const theirs = (await until('the turn of the other computer', 300, () => turnOf(server, 'Other'), 1_000)).username;
  await goesOn({ app: second, server, name: theirs, what: 'the visit of the other computer', posts: 4, label: 'Other' });
  await second.kill();
  const left = (await took(theirs)).at(-1);
  tell(`   the other computer is gone with ${left.took} posts of ${theirs}`);

  // One that begins only now, so that much of it is left.
  const { number: gone } = await turnOf(server, 'Soak');
  const { username: first } = await until('another turn', 600, async () => {
    const turn = await turnOf(server, 'Soak');
    return turn.number !== gone && turn;
  }, 1_000);
  await goesOn({ app, server, name: first, what: 'the visit' });

  // It is switched off in the middle. What is begun goes on to its end, and then the next one
  // has its turn.
  await server.ask('profiles', 'pause', first).catch(() => app.ask(['profiles', 'pause', first]));
  await until('the turn of another one', 300, async () => ![first, undefined].includes((await turnOf(server, 'Soak'))?.username), 1_000);
  const next = (await turnOf(server, 'Soak')).username;
  const visit = (await took(first)).at(-1);
  assert.deepEqual([visit.state, visit.took], ['succeeded', POSTS], 'the visit was not brought to its end');
  tell(`   ${first} is off, ${next} has its turn`);
  await goesOn({ app, server, name: next, what: 'the visit after it' });
  await app.ask(['profiles', 'resume', first]);

  // One that waits for its turn gets another name, and so does the person.
  const mine = (await fives(server)).find(({ name }) => name === 'Soak').five;
  const waits = mine.find(({ username, had }) => !had && username !== next).username;
  const later = `${waits}.new`;
  site.accounts.set(later, site.accounts.get(waits));
  site.accounts.delete(waits);
  await app.ask(['profiles', 'edit', waits, '--rename', later]);
  names[names.indexOf(waits)] = later;

  const done = async (but) => {
    await server.sinceTheRest(0);
    const each = await Promise.all(names.filter((name) => name !== but).map(async (name) => (await took(name)).filter(({ state }) => state === 'succeeded').length));
    return each.every(Boolean);
  };
  await until('the visits of all the others', 1_800, () => done(theirs), 5_000);
  assert.equal((await took(theirs)).length, 1, 'the work of the other computer was taken at once');

  // Three days later.
  await app.quit();
  await server.silentFor('Other', 4);
  await hurry();
  await app.start();
  await until('the profile of the computer that is gone', 1_200, () => done(), 5_000);
  const jobs = await took(theirs);
  tell(`   ${JSON.stringify(jobs)}`);
  const codes = new Set(site.accounts.get(theirs).map(({ code }) => code));
  const again = [...openings(site, began)].filter(([code, times]) => codes.has(code) && times > 1);
  // Only the one that was open when the computer went.
  assert.ok(again.length <= 1, `opened again: ${JSON.stringify(again)}`);

  // The computer comes back with what it remembers, and does not begin that anew.
  const asked = site.asked.length;
  await second.start();
  await sleep(60_000);
  const its = [...openings(site, asked)].filter(([code]) => codes.has(code));
  assert.deepEqual(its, [], 'the computer that came back opened what the other one had');
  const shared = (await fives(server)).flatMap(({ five }) => five.map(({ username }) => username));
  assert.equal(new Set(shared).size, shared.length, `two computers have the same: ${JSON.stringify(shared)}`);

  // One that has collected everything has nothing to stop, and takes part no more all the same.
  for (const each of [app, second]) await each.run(['stop']);
  await server.ask('rota', 'off');
  for (const name of names) await app.ask(['profiles', 'archive', name]);
  for (const name of others) await app.run(['profiles', 'resume', name]);
}

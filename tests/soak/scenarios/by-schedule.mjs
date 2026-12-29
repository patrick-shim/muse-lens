import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'two computers begin by themselves on the day of their chosen profiles, never with the same one, only once, and within one limit';

const LEFT = 3;

export async function run({ site, app, another, server, accounts, tell }) {
  const [one, two, three] = accounts;
  const second = await another();
  const both = [app, second];
  const publish = () => accounts.forEach((account) => site.open(account, [['person'], ['person', 'none'], ['person']]));
  const known = new Set((await server.rows('SELECT id FROM jobs')).map(({ id }) => id));
  const jobs = async () => (await server.rows(`SELECT r.username AS profile, j.id, j.state, u.agent_id AS computer FROM jobs j
    JOIN profiles r ON r.id=j.profile_id LEFT JOIN job_runs u ON u.id=j.current_run_id ORDER BY j.created_at`)).filter(({ id }) => !known.has(id));
  /** Nothing right after a start: the app has yet to ask the server. */
  const own = async (each) => (await each.run(['schedule'])).answers.at(-1)?.own;
  /** Every profile was collected `times` times, and each by the computer that has it. */
  const collected = async (times) => {
    const all = (await jobs()).filter(({ state }) => state === 'succeeded');
    for (const account of accounts) assert.equal(all.filter(({ profile }) => profile === account).length, times, `${account}: ${JSON.stringify(all)}`);
    const whose = (account) => new Set(all.filter(({ profile }) => profile === account).map(({ computer }) => computer));
    assert.deepEqual([whose(one).size, whose(two).size], [1, 1]);
    assert.deepEqual(whose(three), whose(one));
    assert.notDeepEqual(whose(two), whose(one));
  };
  /** Nobody presses anything. A turn is over when the next day is told. */
  const over = (seconds) => until('the end of both turns', seconds, async () => {
    const plans = await Promise.all(both.map(own));
    return plans.every((plan) => plan && !plan.due && Date.parse(plan.due_at) > Date.now());
  }, 3_000).catch(async (error) => { throw new Error(`${error.message}: ${JSON.stringify([await Promise.all(both.map(own)), await jobs()])}`); });

  // Chosen for the first time they begin at once. What the first one has the second does not get.
  publish();
  await app.ask(['schedule', one, three, '--every', 'week']);
  await second.run(['schedule', two, one, '--every', 'week']);
  assert.deepEqual((await own(second)).profiles.map(({ username }) => username), [two]);
  await over(900);
  await collected(1);
  tell('   the first turn is over');

  // The day comes while both are closed, and almost all posts of the day were opened by others.
  await Promise.all(both.map((each) => each.quit()));
  publish();
  await server.restedFor(25);
  const { offers, speed } = await server.ask('speed');
  const most = offers.find((offer) => offer.speed === speed).posts_a_day;
  await server.opened(most - LEFT, 2);
  await server.chosenDayComes();
  const asked = site.asked.length;
  await app.start();
  await second.start();
  const rests = (each) => until('the rest of the day', 600, async () => { const { run } = await each.status(); return run.state === 'waiting' && run.situation === 'pace_day'; }, 1_000)
    .catch(async (error) => { throw new Error(`${error.message}: ${JSON.stringify((await each.status()).run)}`); });
  await Promise.all(both.map(rests));
  const posts = new Set(site.asked.slice(asked).filter(({ path, byPage }) => byPage && path.includes('/p/')).map(({ path }) => path));
  tell(`   ${posts.size} posts were opened within the limit`);
  assert.ok(posts.size <= LEFT, `${posts.size} posts were opened, and ${LEFT} were left`);

  // A day later they go on, bring the turn to its end, and begin no other one.
  await server.restedFor(25);
  await Promise.all(both.map(async (each) => { await each.run(['cancel-wait']); await each.ask(['resume']); }));
  await over(900);
  await collected(2);
  const before = (await jobs()).length;
  await sleep(150_000);
  assert.equal((await jobs()).length, before, 'the turn began once more');
  for (const each of both) await each.ask(['schedule', '--none']);
}

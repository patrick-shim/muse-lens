// What the scenarios about the turns that the server gives need: whose turn it is, which posts were
// opened, and days that go by.
import assert from 'node:assert/strict';
import { until } from './waiting.mjs';

/** Every computer with its five and its turn. */
export const fives = async (server) => (await server.ask('rota')).computers;
/** The turn of the computer with this name. */
export const turnOf = async (server, label) => (await fives(server)).find(({ name }) => name === label)?.turn;
/** The posts whose pages were opened since, each time once more. */
export function openings(site, since) {
  const codes = site.asked.slice(since).filter(({ byPage }) => byPage).flatMap(({ path }) => /\/p\/([\w-]+)/.exec(path)?.[1] ?? []);
  const times = new Map();
  codes.forEach((code, at) => code !== codes[at - 1] && times.set(code, (times.get(code) ?? 0) + 1));
  return times;
}
/** The jobs of a profile on which a computer worked, the first one first, each with how many
 *  posts it took and how many it left to the next. */
export const visits = (server, name) => server.rows(`SELECT j.id, j.state, (SELECT count(*)::int FROM job_posts t WHERE t.job_id=j.id AND t.job_state='accepted') AS took,
    (SELECT count(*)::int FROM job_posts t WHERE t.job_id=j.id AND t.job_state='deferred_limit') AS left
  FROM jobs j JOIN profiles r ON r.id=j.profile_id WHERE r.username='${name}' AND EXISTS (SELECT FROM job_runs x WHERE x.job_id=j.id) ORDER BY j.created_at`);
/** Until `posts` more of the visit to `name` are done, and nobody else has the turn. */
export async function goesOn({ app, server, name, posts = 2, what, seconds = 600, label = 'Soak' }) {
  let before;
  await until(what, seconds, async () => {
    const { run } = await app.status();
    if (run.profile !== name || run.state !== 'working' || run.postsTotal === undefined) return false;
    before ??= run.postsDone;
    return run.postsDone >= before + posts;
  }, 1_000).catch(async (error) => {
    throw new Error(`${error.message}: ${JSON.stringify([(await app.status()).run, await fives(server)])}`);
  });
  assert.equal((await turnOf(server, label))?.username, name, `${what}: somebody else has the turn`);
}

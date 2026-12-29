import { sleep } from '../world/waiting.mjs';

export const title = 'the database answers but takes no change for two minutes';

export async function run({ site, app, server, account }) {
  site.open(account, Array.from({ length: 6 }, () => ['person', 'person', 'none']));
  await app.collectUntil(account, 1);
  await server.database.readOnly(true);
  try {
    await app.seesProblem('database_read_only');
    await sleep(60_000);
  } finally {
    await server.database.readOnly(false);
  }
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
  const given = await server.givenUp();
  if (given.length) throw new Error(`photos were given up: ${JSON.stringify(given)}`);
}

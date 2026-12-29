import { until } from '../world/waiting.mjs';

export const title = 'the app tells how the server does, and only calls it away when it is';

export async function run({ app, server, tell }) {
  // The app asks once a minute.
  const health = (what, wanted) =>
    until(what, 150, async () => {
      const said = await app.ask(['health']);
      return said?.parts && wanted(said);
    }, 2_000);
  // Its disk may be nearly full on the computer of this test, which is no matter here.
  const fine = (said) => !said.trouble && ['server', 'database', 'archive'].every((part) => said.parts.some((each) => each.part === part));
  await health('the state of the server', fine);
  await server.database.kill();
  await health('the word that the database is away', (said) => said.trouble === 'database_away');
  await server.database.start();
  await health('a database that is back', fine);
  await server.kill();
  await health('the word that the server is away', (said) => said.trouble === 'server_away');
  await server.start();
  await health('a server that is back', fine);
  const errors = (await app.logs(400)).filter((line) => JSON.stringify(line).includes('The engine did not ask'));
  if (errors.length) throw new Error(`the engine refused to ask: ${JSON.stringify(errors[0])}`);
  tell('   the app knew every state of the server');
}

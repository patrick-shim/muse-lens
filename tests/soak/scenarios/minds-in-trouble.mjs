import { Owner } from '../world/owner.mjs';
import { Trouble } from '../world/trouble.mjs';

export const title = 'the owner presses the buttons in any order while the server, the app, its engine and Instagram break down between them';

const TURNS = 40;

export async function run({ site, app, server, accounts, random, tell }) {
  const owner = new Owner({ app, accounts, random, tell, server });
  for (const account of accounts) site.open(account, Array.from({ length: 4 }, () => owner.any([['person', 'person'], ['person', 'none'], ['person']])));
  await new Trouble({ site, server, apps: [app], random, note: (text) => owner.note(text) }).during(TURNS, () => owner.turn());
  await server.ready();
  await owner.collectsAll();
}

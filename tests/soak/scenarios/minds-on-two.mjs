import { Owner } from '../world/owner.mjs';
import { Trouble } from '../world/trouble.mjs';

export const title = 'the buttons of two computers are pressed in any order for the same profiles while everything breaks down between them';

const TURNS = 50;

export async function run({ site, app, another, server, accounts, random, tell }) {
  const second = await another();
  const trail = [];
  const owners = [app, second].map((one, index) => new Owner({ app: one, accounts, random, tell, server, trail, name: `computer ${index + 1}` }));
  const [first] = owners;
  for (const account of accounts) site.open(account, Array.from({ length: 4 }, () => first.any([['person', 'person'], ['person', 'none'], ['person']])));
  await new Trouble({ site, server, apps: [app, second], random, note: (text) => first.note(text) }).during(TURNS, () => first.any(owners).turn());
  await server.ready();
  // What the one lets go of, the other brings to an end, whoever began it.
  const [one, other] = random() < 0.5 ? owners : owners.toReversed();
  await other.stops();
  await one.collectsAll();
  await other.collectsAll();
}

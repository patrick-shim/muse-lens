import { Owner } from '../world/owner.mjs';
import { sleep } from '../world/waiting.mjs';

export const title = 'the owner presses the buttons in any order, some of them many times';

const TURNS = 45;

export async function run({ site, app, server, accounts, random, tell }) {
  const owner = new Owner({ app, accounts, random, tell, server });
  for (const account of accounts) site.open(account, Array.from({ length: 4 }, () => owner.any([['person', 'person'], ['person', 'none'], ['person']])));
  for (let turn = 0; turn < TURNS; turn++) {
    await owner.turn();
    await sleep(random() < 0.4 ? 0 : random() * 12_000);
  }
  await owner.collectsAll();
}

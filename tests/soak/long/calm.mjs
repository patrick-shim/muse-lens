// Some minutes of an ordinary day: people publish, the app collects, captions are written, nothing breaks.
import { sleep } from '../world/waiting.mjs';

const KINDS = ['person', 'person', 'person', 'person', 'unsure', 'none', 'video'];

/** Gives back the seconds that the app took for one photo. */
export async function ordinary({ site, server, app, captions, accounts, random }) {
  const any = (some) => some[Math.floor(random() * some.length)];
  const post = () => Array.from({ length: 1 + Math.floor(random() * 5) }, () => any(KINDS));
  const busy = accounts.filter(() => random() < 0.6);
  if (!busy.length) busy.push(any(accounts));
  let photos = 0;
  for (const account of busy) {
    const posts = Array.from({ length: 1 + Math.floor(random() * 4) }, post);
    photos += posts.flat().length;
    site.open(account, posts);
  }
  // Now and then the same photo comes in a post of somebody else, and an old post goes.
  if (random() < 0.3) site.again(any(site.accounts.get(busy[0])), any(accounts.filter((each) => each !== busy[0])));
  if (random() < 0.2) site.remove(busy[0], site.accounts.get(busy[0]).at(-1).code);
  const began = Date.now();
  await app.finish('collect', '--all');
  const seconds = (Date.now() - began) / 1000 / photos;
  await captions.written(server);
  // Nobody is there for a while, mostly a short one.
  await sleep(random() * (random() < 0.1 ? 600_000 : 30_000));
  return Math.round(seconds * 10) / 10;
}

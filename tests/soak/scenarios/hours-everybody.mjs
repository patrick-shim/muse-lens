import { overTheHours } from './hours.mjs';

export const title = 'the hours end while every profile is collected, another app is put in the place of this one, and the next hours begin by themselves';

export async function run({ site, app, server, accounts }) {
  for (const account of accounts) site.open(account, Array.from({ length: 9 }, () => ['person', 'person']));
  await overTheHours({ site, app, server, words: ['collect', '--all'], away: () => app.quit() });
  for (const account of accounts) await app.settle(account);
}

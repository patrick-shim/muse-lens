export const title = 'the work on one of all profiles ended for good, and the others do not wait for it';

export async function run({ site, server, app, accounts }) {
  for (const account of accounts) site.open(account, [['person'], ['person', 'none'], ['person']]);
  await app.ask(['collect', '--all']);
  await app.reached((run) => run.state === 'working' && run.postsDone >= 1, 'a finished post');
  const { profile } = (await app.status()).run;
  await app.kill();
  await server.gaveUp(profile);
  await app.start();
  await app.finish('resume');
  const [{ open }] = await server.rows(`SELECT count(*) AS open FROM jobs WHERE state NOT IN ('succeeded','failed','cancelled')`);
  if (open) throw new Error(`${open} profiles still wait`);
  // The next run looks at that profile anew.
  await app.finish('collect', profile);
}

import assert from 'node:assert/strict';

export const title = 'profiles without posts or photos, private, gone and without an answer: each says why, and the others go on';

export async function run({ site, app, accounts, account, random }) {
  const empty = `soak_${Math.floor(random() * 1e9)}`;
  await app.ask(['profiles', 'add', empty, '--folder', empty]);
  site.accounts.set(empty, []);
  await app.finish('collect', empty);
  // Nothing but videos is no error either.
  site.open(empty, [['video'], ['video', 'video']]);
  await app.finish('collect', empty);
  assert.equal((await app.status()).run.situation, undefined);

  // Alone, the owner is told why, and nothing of it stays in the way.
  site.open(account, [['person']]);
  for (const [why, situation] of [['private', 'profile_private'], ['gone', 'profile_gone']]) {
    site.hidden.set(account, why);
    const { code } = await app.run(['collect', account, '--wait', '--timeout', '600'], { seconds: 660 });
    assert.notEqual(code, 0, why);
    await app.told(situation);
  }
  site.hidden.clear();
  await app.finish('collect', account);

  // Among others only that one is passed over.
  for (const each of accounts) site.open(each, [['person']]);
  for (const why of ['private', 'gone', 'blank']) {
    site.hidden.set(account, why);
    await app.finish('collect', '--all');
    const said = JSON.stringify(await app.logs(400));
    assert.match(said, { private: /This profile is private/, gone: /no profile with this name/, blank: /grid did not become ready/ }[why]);
  }
  site.hidden.clear();
  await app.finish('collect', '--all');
  await app.ask(['profiles', 'archive', empty]);
}

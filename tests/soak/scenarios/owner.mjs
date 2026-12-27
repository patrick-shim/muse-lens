import assert from 'node:assert/strict';

export const title = 'what an owner changes beside collecting: profiles and which photos to keep';

export async function run({ site, app, server, account, random }) {
  const name = `soak_${Math.floor(random() * 1e9)}`;
  await app.ask(['profiles', 'add', name, '--folder', name]);
  await app.ask(['profiles', 'priority', name, 'highest']);
  await app.ask(['profiles', 'pause', name]);
  await app.ask(['profiles', 'resume', name]);
  assert.match(JSON.stringify(await app.ask(['profiles', 'list'])), new RegExp(name));
  site.open(name, [['person'], ['none', 'person']]);
  await app.finish('collect', name);
  // Put away: its photos stay, and the server collects it no more.
  await app.ask(['profiles', 'archive', name]);
  const [{ archived }] = await server.rows(`SELECT archived_at IS NOT NULL AS archived FROM profiles WHERE username='${name}'`);
  assert.equal(archived, true);

  await app.ask(['photo-choice', 'person']);
  await app.ask(['photo-choice', 'any_trace']);
  site.open(account, [['unsure'], ['person']]);
  await app.finish('collect', account);
  await app.ask(['check']);
}

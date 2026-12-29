import assert from 'node:assert/strict';

export const title = 'the engine runs but does nothing any more: the app ends it after three minutes, and no photo of a finished post is fetched again';
/** So often the app has to end an engine here. */
export const hangs = 1;

export async function run({ site, server, app, account }) {
  site.open(account, [['person', 'person'], ['person', 'none'], ['person'], ['person', 'person'], ['person']]);
  await app.collectUntil(account, 2);
  await app.freezeEngine();
  const done = await server.rows(`SELECT o.shortcode AS code FROM job_posts s JOIN jobs j ON j.id=s.job_id JOIN profiles p ON p.id=j.profile_id
    JOIN posts o ON o.id=s.post_id WHERE p.username='${account}' AND s.carousel_complete AND NOT j.state='succeeded'`);
  assert.ok(done.length >= 2);
  const before = site.asked.length;
  await app.told('engine_again', 260);
  const why = await app.settle(account);
  if (why) throw new Error(`the owner had to go on: ${JSON.stringify(why)}`);
  const again = site.asked.slice(before).filter(({ byPage, path }) => !byPage && done.some(({ code }) => path.includes(`/${code}_`)));
  assert.deepEqual(again, []);
}

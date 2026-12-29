import assert from 'node:assert/strict';

export const title = 'Instagram shows its posts in another way, and not one can be read';

export async function run({ site, app, account }) {
  site.open(account, Array.from({ length: 12 }, () => ['person']));
  site.redesigned = true;
  try {
    const { code } = await app.run(['collect', account, '--wait', '--timeout', '900'], { seconds: 960 });
    assert.notEqual(code, 0);
    await app.told('page_changed');
  } finally {
    site.redesigned = false;
  }
  // The app was changed, too. What was passed over before is opened again.
  await app.finish('resume');
  await app.finish('collect', account);
}

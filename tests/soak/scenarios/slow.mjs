export const title = 'every answer of Instagram takes seconds';

export async function run({ site, app, account, random }) {
  site.open(account, [['person'], ['none', 'person'], ['person']]);
  site.slow = 1_000 + random() * 3_000;
  try {
    await app.finish('collect', account);
  } finally {
    site.slow = 0;
  }
}

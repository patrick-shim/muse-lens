import { chromium } from 'playwright';

const [address, password] = process.argv.slice(2);
const browser = await chromium.launch({ channel: 'chrome' });
const page = await browser.newPage({ viewport: { width: 1280, height: 850 } });
let n = 0;
const look = async (what) => {
  await page.waitForTimeout(2500);
  console.log(`\n--- ${what} ${page.url()}\n${(await page.locator('body').innerText()).slice(0, 2500)}`);
  console.log(`@@SHOT ${++n}-${what} ${(await page.screenshot({ type: 'jpeg', quality: 55 })).toString('base64')}`);
};
let bad = 0;
const step = async (what, act) => { try { await act(); } catch (e) { bad++; console.log(`!!!! ${what}: ${e.message.split('\n').slice(0, 6).join(' | ')}`); } await look(what); };
page.setDefaultTimeout(8000);
await step('open', () => page.goto(address));
await step('sign-in', async () => {
  for (const box of await page.locator('input:visible:not([type=checkbox])').all()) await box.fill((await box.getAttribute('type')) === 'password' ? password : 'admin');
  await page.getByRole('button', { name: /sign in/i }).click();
});
for (const name of ['Computers', 'Settings', 'Gallery', 'Overview']) await step(name, () => page.getByRole('link', { name }).or(page.getByRole('button', { name })).or(page.getByRole('tab', { name })).first().click());
await step('Settings-again', () => page.getByRole('link', { name: 'Settings' }).or(page.getByRole('button', { name: 'Settings' })).first().click());
await step('Password', () => page.getByRole('link', { name: /^Password/ }).or(page.getByRole('button', { name: /^Password/ })).or(page.getByRole('tab', { name: /^Password/ })).first().click());
await step('changed', async () => {
  const boxes = await page.locator('input[type=password]:visible').all(); console.log(`${boxes.length} boxes`);
  for (const [i, box] of boxes.entries()) await box.fill(i ? 'a-new-password-1' : password);
  await page.getByRole('button', { name: /change|save/i }).last().click();
});
await browser.close();
process.exitCode = bad ? 1 : 0;

// The browser on the same computer: signs in to the server and looks at Computers.
import { chromium } from 'playwright';
const [address, password, act] = process.argv.slice(2);
const browser = await chromium.launch({ channel: process.platform === 'win32' ? 'msedge' : 'chrome' });
const page = await browser.newPage({ viewport: { width: 1280, height: 850 } });
page.setDefaultTimeout(30000);
const look = async (what) => { await page.waitForTimeout(3000);
  console.log(`--- ${what}\n${(await page.locator('body').innerText()).slice(0, 2500)}`);
  console.log(`@@SHOT web-${what} ${(await page.screenshot({ type: 'jpeg', quality: 55 })).toString('base64')}`); };
await page.goto(address);
for (const box of await page.locator('input:visible:not([type=checkbox])').all()) await box.fill((await box.getAttribute('type')) === 'password' ? password : 'admin');
await page.getByRole('button', { name: /sign in/i }).click();
await page.getByRole('link', { name: 'Computers' }).or(page.getByRole('button', { name: 'Computers' })).first().click();
await look(`computers-${act}`);
if (act === 'accept') { await page.getByRole('button', { name: /^Accept/ }).first().click(); await look('accept-1');
  const more = page.getByRole('dialog').getByRole('button', { name: /^Accept/ }); if (await more.count()) { await more.first().click(); await look('accept-2'); } }
if (act === 'gallery') { await page.getByRole('link', { name: 'Gallery' }).or(page.getByRole('button', { name: 'Gallery' })).first().click(); await look('gallery'); }
await browser.close();

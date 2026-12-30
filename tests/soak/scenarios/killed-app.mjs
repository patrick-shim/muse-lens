import { sleep } from '../world/waiting.mjs';

export const title = 'the app is killed in the middle and started again, and goes on by itself unless its owner had paused it';

export async function run({ site, app, account }) {
  // With it on this would show nothing: after a breakdown it does not count.
  await app.ask(['auto-resume', 'off']);
  site.open(account, [['person', 'person'], ['person'], ['person', 'none'], ['person']]);
  await app.collectUntil(account, 1);
  await app.kill();
  await app.start();
  const { said } = await app.status();
  if (!said?.includes('갑자기 꺼졌습니다')) throw new Error(`the owner is not told that the app was gone, but: ${said}`);
  // It does not wait for the two minutes that the server would keep the place of the one before.
  await app.reached((run) => run.state === 'done' || (run.state === 'working' && !['prepare', undefined].includes(run.step)), 'a new page of Instagram', 30);
  await app.reached((run) => run.state === 'done', 'the end of work that goes on by itself', 400);

  site.open(account, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.ask(['pause']);
  await app.kill();
  await app.start();
  await app.reached((run) => run.state === 'paused', 'the paused work', 60);
  await sleep(20_000);
  const { run } = await app.status();
  if (run.state !== 'paused') throw new Error(`work that its owner paused is ${run.state} after a new start`);
  await app.finish('resume');
  await app.ask(['auto-resume', 'on']);
}

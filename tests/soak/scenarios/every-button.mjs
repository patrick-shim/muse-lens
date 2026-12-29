import { writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { until } from '../world/waiting.mjs';
import { Hands } from '../world/hands.mjs';
import { Walk } from '../world/walk.mjs';

export const title = 'every button and field of the app does something or says why not, on a new computer and on one in use';

export async function run({ site, server, app, captions, accounts, account, newcomer, tell }) {
  await app.quit();
  const { address } = await server.ask('computers', 'waiting');
  const wrong = [];
  /** One app from its start to its end, looked at with other eyes than those of the command line. */
  const with_ = async (one, what, work) => {
    await one.start({ open: true });
    const hands = await Hands.on(one);
    const walk = new Walk({ hands, app: one, tell, words: {
      '서버 주소': address, '컴퓨터 이름': 'Second', '인스타그램 이름': 'soak_added', '폴더': 'soak_added', '찾기': 'soak', '프로필': 'soak',
      '이름': 'Study', '주소': captions.model.address, '모델': captions.model.name, '마지막 때': '2026-12-30T10:00',
    } });
    try {
      await work(walk, hands);
    } catch (error) {
      const picture = join(tmpdir(), `every-button-${what}.png`);
      writeFileSync(picture, await hands.picture());
      tell(`   as it looked: ${picture}`);
      throw error;
    } finally {
      tell(`   ${what}: ${walk.count} pressed, ${walk.wrong.length} wrong`);
      wrong.push(...walk.wrong.map((each) => `${what}: ${each}`));
      hands.close();
    }
  };

  const fresh = newcomer();
  await with_(fresh, 'new', async (walk) => {
    await walk.everything({ last: /연결|로그인/ });
    // Its own request was taken back by the button beside it.
    await walk.again('연결 요청');
    const digits = await until('the number of the new computer', 60, async () => (await server.ask('computers', 'waiting')).waiting[0]?.digits);
    await server.ask('computers', 'accept', digits);
    await until('the connection', 60, async () => (await fresh.status()).engine.connection === 'connected');
    await walk.everything();
  });
  await fresh.quit();

  // Its command line speaks to the app, which is off here.
  try {
    site.open(account, Array.from({ length: 5 }, () => ['person', 'none', 'unsure', 'person']));
    await with_(app, 'used', async (walk) => {
      await captions.start();
      await walk.everything({ last: /로그인|지우|보관/ });
    });
  } finally {
    await captions.stop();
  }
  if (wrong.length) throw new Error(`${wrong.length} wrong:\n  ${wrong.join('\n  ')}`);
  // Wherever the buttons left the work, it can be brought to its end: first what runs now, if anything.
  await app.settle(account);
  await app.finish('collect', account);
  // The switch was pressed too, and the next scenario starts from what a new app has.
  await app.ask(['auto-resume', 'off']);
}

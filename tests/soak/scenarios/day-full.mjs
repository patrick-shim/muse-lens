// The posts of a day are used up. The app says so before anything is begun, does not take it for a
// refusal by Instagram, and offers nothing that would not help.
import assert from 'node:assert/strict';
import { sleep, until } from '../world/waiting.mjs';

export const title = 'the posts of a day are used up: another profile gets only its list, and the owner is told when the photos come';

const HOUR = 3_600_000;
/** Minutes since midnight in Korea, where the hours are read. */
const minute = () => (Math.floor(Date.now() / 60_000) + 9 * 60) % 1440;
const clock = (at) => `${Math.floor(at / 60)}:${String(at % 60).padStart(2, '0')}`;

export async function run({ site, app, server, account, other, look = async () => undefined }) {
  site.open(account, Array.from({ length: 5 }, () => ['person']));
  site.open(other, [['person'], ['person']]);
  await app.collectUntil(account, 1);
  await app.ask(['stop']);
  const aDay = await server.aDay();
  await server.opened(aDay);
  const knows = async (what, right) => {
    let run;
    return until(what, 150, async () => { ({ run } = await app.status()); return right(run) && run; })
      .catch((error) => { throw new Error(`${error.message}. The app said: ${JSON.stringify(run)}`); });
  };

  // Told where the profile is chosen, before a start.
  await app.ask(['choose', other]);
  const before = await knows('the word before a start', ({ begins, day }) => begins && day);
  assert.ok(before.day.opened >= aDay && before.day.most === aDay, JSON.stringify(before));
  assert.ok(before.begins.postsFrom > Date.now() + 23 * HOUR && before.begins.listsFrom === undefined, JSON.stringify(before));
  await look('choosing');

  // In the hours of rest the day is still what the photos wait for.
  // More than an hour away: a shorter wait is sat out in the middle of the list, as a pause of the run.
  const opens = (minute() + 120) % 1440;
  await app.ask(['hours', '--on', '--windows', opens < 1380 ? `${clock(opens)}-${clock(opens + 60)}` : '10:00-11:00']);
  try {
    await app.ask(['collect', other]);
    const rests = await knows('the rest', ({ state, situation }) => state === 'waiting' && situation === 'pace_day');
    assert.ok(rests.day.opened >= aDay && rests.lists.postsFrom > rests.until && rests.refusal === undefined, JSON.stringify(rests));
    await look('resting');
    // Without the hours nothing would come of it either.
    const { code, answers } = await app.run(['hours', '--once']);
    assert.equal(code, 1, JSON.stringify(answers));
    assert.match(answers.at(-1).error.message.replaceAll(',', ''), new RegExp(`하루 양 ${aDay}개를 다 썼습니다`));
    await sleep(3_000);
    assert.equal((await app.status()).run.state, 'waiting');
  } finally {
    await app.ask(['hours', '--off']);
  }

  await server.restedFor(25);
  await app.run(['cancel-wait']);
  await app.finish('collect', other);
  assert.equal((await knows('the day after', ({ day }) => !day)).begins, undefined);
  await app.finish('collect', account);
}

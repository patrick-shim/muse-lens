// A run of hours or days over all that the suite has. A failure does not end it: what was said is
// kept, everything is put right, and the run goes on with new profiles.
import { join } from 'node:path';
import { check } from '../world/books.mjs';
import { ordinary } from './calm.mjs';
import { look } from './measure.mjs';
import { deck, stretches, TROUBLES } from './plan.mjs';
import { Folder } from './report.mjs';
import { updated } from './update.mjs';

/** So many posts a profile gets. Then a new one takes its place, as the pages of this Instagram carry all of them. */
const POSTS = 60;
/** So often in a row a run is put right. After that something is broken for good. */
const TRIES = 3;
/** A quiet stretch begins at noon by the clock of the server and is over by then, see `plan.mjs`. */
const EVENING = 21;

/** `world` is what a scenario gets, and `second`, `names` of the versions and the `next` app. `stopping` ends it after a turn. Gives back whether all was well. */
export async function long(world, { hours, path, scenarios, seed, stopping }) {
  const { site, server, app, captions, accounts, random, tell, next } = world;
  const folder = new Folder(path);
  const began = Date.now();
  const run = { asked: hours, began, now: began, seed, versions: world.versions, turns: [], looks: [] };
  const known = new Set();
  let numbers = 0;
  let failedInARow = 0;
  /** Whether the server has its next version already. It may refuse the app of before. */
  let serverIsNext = false;
  /** Whether the app can be looked into now. */
  let open = false;
  const group = new Map(Object.entries(TROUBLES).flatMap(([name, some]) => some.map((one) => [one, name])));
  tell(`the report: ${join(path, 'report.md')}`);

  const versions = async () => {
    const { version, build } = await server.version();
    run.versions.server = [...new Set([...(run.versions.server?.split(' → ') ?? []), `${version}(${build})`])].join(' → ');
  };
  const newFaces = async (which) => {
    for (const old of which) {
      const name = `soak_long_${++numbers}`;
      await app.ask(['profiles', 'add', name, '--folder', name]);
      site.open(name, [['person'], ['person', 'none']]);
      accounts[accounts.indexOf(old)] = name;
      // Its photos stay. With work that nobody could finish it cannot go, and is only left alone.
      await app.run(['profiles', 'archive', old]);
      site.retire(old);
      // Or a scenario that is only about another one would leave its first posts missing.
      await app.finish('collect', name);
    }
  };
  const settled = async () => {
    const { wrong, photos } = await check({ site, server });
    const news = wrong.filter((each) => !known.has(each));
    for (const each of news) known.add(each);
    return { wrong: news, all: wrong, photos };
  };
  const evidence = async (error) => {
    const lines = (some) => some.map((line) => JSON.stringify(line)).join('\n');
    return folder.keep(`failed-${String(run.turns.length + 1).padStart(3, '0')}`, {
      'error.txt': `${error.stack ?? error}\n`,
      'status.json': JSON.stringify(await app.status().catch(String), null, 1),
      'app.jsonl': await app.logs(3_000).then(lines, String),
      'server.log': await server.said().then((said) => said.slice(-2_000_000), String),
      'captions.txt': captions.said,
    });
  };
  /** All is switched on again, and the work that was begun is brought to its end. */
  const mend = async () => {
    site.mend();
    for (const model of captions.models) Object.assign(model, { slow: 150, useless: 0 });
    await world.second()?.kill().catch(() => {});
    await app.kill().catch(() => {});
    await server.mend();
    await app.start({ open });
    if (serverIsNext) await app.update(next, { open });
    await app.run(['hours', '--off']);
    await captions.start();
    for (const account of accounts) {
      await server.restedFor(25, true);
      // It may have gone on by itself by now, or stand still and wait for somebody.
      await app.run(['wait', '--timeout', '600'], { seconds: 660 });
      await app.finish('collect', account).catch((error) => tell(`   ${account} stays as it is: ${error.message.split('\n')[0]}`));
    }
    await app.run(['stop']);
  };

  /** One thing that is done, and whether all is right after it. */
  const turn = async (kind, name, title, work, { stretch, hangs = 0 } = {}) => {
    const at = Date.now();
    const one = { at, kind, group: { calm: '평소의 수집', update: '업데이트' }[kind] ?? group.get(name) ?? '그 밖의 일', name, title };
    tell(`${run.turns.length + 1}. ${name}: ${title}`);
    const seen = app.hands.length;
    let photoSeconds;
    try {
      // The night is not collected in, and a new rest of the app would else take most of the run, see run.mjs.
      // In a quiet stretch the server runs on, or a new start of it would hide what only ever grows.
      await server.noon(stretch === undefined ? undefined : EVENING);
      await server.restedFor(25, true);
      await captions.start();
      photoSeconds = await work();
      await world.second()?.quit().catch(() => {});
      const { wrong, photos } = await settled();
      one.photos = photos;
      if (wrong.length) throw Object.assign(new Error(`the books are wrong: ${wrong.slice(0, 5).join('; ')}`), { wrong });
      const hung = (await app.logs(20_000)).filter(({ time, fields }) => Date.parse(time) >= at && /said nothing for minutes/.test(fields?.message));
      if (hung.length !== hangs) throw new Error(`the app ended an engine as hanging ${hung.length} times`);
      failedInARow = 0;
      tell(`   ok, ${photos} photos`);
    } catch (error) {
      tell(`   FAILED  ${error.message}`);
      Object.assign(one, { error: String(error.message ?? error), wrong: error.wrong });
      one.folder = await evidence(error);
      try {
        if (++failedInARow > TRIES) throw new Error(`${TRIES} turns in a row failed`);
        await mend();
        // What was not saved only because the work was cut off is there by now. What is wrong still, or was after work that had ended, stays in the report.
        const { all, photos } = await settled();
        Object.assign(one, { photos, mended: true, wrong: [...new Set([...(error.wrong ?? []), ...all.filter((each) => !run.turns.some(({ wrong }) => wrong?.includes(each)))])] });
        // What the failure left behind in these profiles shall not trouble the next turns.
        await newFaces([...accounts]);
      } catch (again) {
        run.stopped = `${name} 뒤에 되돌리지 못했습니다. ${again.message.split('\n')[0]}`;
        tell(`   it cannot go on: ${again.message}`);
      }
    }
    // What a person does as part of a scenario is no trouble. This is what they had to do to help.
    one.hands = app.hands.slice(seen);
    one.seconds = Math.round((Date.now() - at) / 1000);
    run.turns.push(one);
    // Only a turn looks back at what was asked, and over days this is a lot.
    site.asked.length = 0;
    const found = { at: Date.now(), kind, stretch, photos: one.photos, photoSeconds, ...(await look(world, open && !one.error)) };
    run.looks.push(found);
    folder.look(found);
    run.now = Date.now();
    folder.write(run);
    if (run.stopped) return;
    const full = accounts.filter((account) => (site.accounts.get(account)?.length ?? 0) >= POSTS);
    if (full.length) await newFaces(full).catch((error) => tell(`   no new profiles: ${error.message}`));
  };
  const over = (until) => run.stopped || stopping() || Date.now() - began >= until;

  await versions();
  await newFaces([...accounts]);
  const any = deck(scenarios, random);
  let updates = 0;
  const update = async (what) => {
    const account = accounts[updates++ % accounts.length];
    const title = { server: '수집 도중 서버를 업데이트', app: '수집 도중 앱을 업데이트', both: '수집 도중 서버와 앱을 차례로 업데이트' }[what];
    let refused = false;
    await turn('update', `update-${what}`, title, async () => {
      serverIsNext ||= what !== 'app';
      ({ refused } = await updated({ ...world, account }, what, next));
    });
    if (refused) tell('   the server takes no work of the app of before, which was replaced at once');
    if (what !== 'app') await versions().catch(() => {});
    if ((what !== 'server' || refused) && !run.turns.at(-1).error && world.nextName) run.versions.app = `${world.versions.app.split(' → ')[0]} → ${world.nextName}`;
  };
  for (const [stretch, { kind, until }] of stretches(hours).entries()) {
    if (over(until)) continue;
    tell(kind === 'calm' ? '-- a quiet stretch' : '-- a stretch with trouble');
    open = kind === 'calm';
    await app.quit().catch(() => app.kill().catch(() => {}));
    if (open) await server.noon(13);
    await app.start({ open });
    if (open) {
      for (let round = 1; !over(until); round++) await turn('calm', `calm-${round}`, '평소처럼 수집', () => ordinary(world), { stretch });
      continue;
    }
    // The first ones lead to the next version. Those of later stretches install it once more.
    const parts = stretch === 1 ? ['server', 'app'] : ['both'];
    for (const what of parts) if (!over(until)) await update(what);
    for (let round = 0; !over(until); round++) {
      const scenario = any();
      const at = round % accounts.length;
      const [account, other] = [accounts[at], accounts[(at + 1) % accounts.length]];
      await turn('trouble', scenario.name, scenario.title, () => scenario.run({ ...world, account, other }).then(() => undefined), { hangs: scenario.hangs });
    }
  }
  // Once more all of it, also what an earlier turn left behind.
  if (!run.stopped) await turn('calm', 'last', '마지막으로 모두 한 번 더', async () => { await app.finish('collect', '--all'); await captions.written(server); });
  run.wrong = await check({ site, server }).then(({ wrong }) => wrong, () => []);
  Object.assign(run, { now: Date.now(), ended: true });
  const passed = folder.write(run);
  tell(`the report: ${join(path, 'report.md')}`);
  return passed || (!run.turns.some(({ error }) => error) && !run.stopped && !run.wrong.length);
}

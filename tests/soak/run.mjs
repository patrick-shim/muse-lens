// The whole suite against an Instagram, a server and an archive that exist only for this run:
// the real app and engine, the real server image, a disposable database. Nothing of it can reach
// Instagram, the server at home or its archive. See README.md.
//   node tests/soak/run.mjs [--scenarios collect,…] [--minutes 480] [--seed 7] [--keep] [--privileged]
//   node tests/soak/run.mjs --hours 7 --report FOLDER    what long.sh starts: a failure does not end it
import '../../ui/tests/korean.mjs';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statfsSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { long } from './long/long.mjs';
import { TROUBLES } from './long/plan.mjs';
import { times } from './world/times.mjs';
import { until } from './world/waiting.mjs';
import { App, CLIENTS, getsPhotosOnlyFrom } from './world/app.mjs';
import { check } from './world/books.mjs';
import { Captions } from './world/captions.mjs';
import { Instagram } from './world/instagram.mjs';
import { startServer } from './world/server.mjs';
import { system } from './world/system.mjs';

// The engine that is built with `--features soak` gets photos only from SITE_PORT.
// Built and run with another MUSELENS_SOAK_SITE_PORT, a second run fits beside the first.
const SITE_PORT = Number(process.env.MUSELENS_SOAK_SITE_PORT ?? 18443);
const SERVER_PORT = SITE_PORT - 362;
const here = fileURLToPath(new URL('.', import.meta.url));
const all = readdirSync(join(here, 'scenarios')).map((file) => file.replace(/\.mjs$/, '')).sort();
const { values } = parseArgs({
  options: {
    scenarios: { type: 'string' },
    /** Also what needs a privileged container. Not where Docker runs anything else. */
    privileged: { type: 'boolean', default: false },
    minutes: { type: 'string', default: '0' },
    seed: { type: 'string', default: String(Date.now() % 1_000_000) },
    engine: { type: 'string', default: join(here, '../../clients/engine/target/debug', system.program('muselens-engine')) },
    muselens: { type: 'string', default: join(here, '../../server/target/debug', system.program('muselens')) },
    /** The folder `clients` of another version, for an old app with this server. Its engine and `muselens` go with it. */
    clients: { type: 'string', default: CLIENTS },
    image: { type: 'string', default: 'muselens-soak-server' },
    /** The server that takes the place of the first one in `updated-server`. */
    'next-image': { type: 'string' },
    // The sources of the images, when they are not of this checkout: their databases may differ.
    source: { type: 'string' },
    'next-source': { type: 'string' },
    /** How many seconds a collection may take. For a run in which nothing goes wrong, so that it fails soon. */
    patience: { type: 'string' },
    keep: { type: 'boolean', default: false },
    /** A long run of so many hours, by `long/plan.mjs`. Its report goes into the folder `report`. */
    hours: { type: 'string' },
    report: { type: 'string' },
    // The app that takes the place of the first one in it.
    'next-clients': { type: 'string' },
    'next-engine': { type: 'string' },
    'next-muselens': { type: 'string' },
  },
});
const asked = await Promise.all(
  (values.scenarios?.split(',') ?? (values.hours ? Object.values(TROUBLES).flat() : all)).map(async (name) => ({ name, ...(await import(pathToFileURL(join(here, 'scenarios', `${name}.mjs`)).href)) })),
);
const base = process.env.MUSELENS_TEST_BASE ?? homedir();
/** Only a small disk that is there for the test is ever filled up. */
const disk = statfsSync(base);
const small = disk.blocks * disk.bsize < 4 * 1024 ** 3;
/** What a scenario asks for that is not there. */
const lacks = (each) =>
  each.privileged && !values.privileged ? 'only with --privileged. It uses the disks of the computer that runs Docker, so never where Docker runs anything else'
  : each.fillsDisk && !small ? 'only with MUSELENS_TEST_BASE on a disk of less than 4 GiB, which is filled up'
  : each.updates && !values['next-image'] ? 'only with --next-image'
  : undefined;
// Those that need profiles without posts come first, and only once.
const scenarios = asked.filter((each) => !lacks(each)).sort((a, b) => Number(!!b.fresh) - Number(!!a.fresh));
const left = asked.filter(lacks).map((each) => `${each.name}: ${lacks(each)}`).join('. ');
if (left && values.scenarios) throw new Error(left);
if (values.hours && !(Number(values.hours) > 0 && values.report)) throw new Error('--hours needs a number of hours, and --report the folder for its report');

/** Always the same order for the same seed, so a failure can be repeated. */
let state = Number(values.seed) >>> 0;
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
};
const began = Date.now();
const tell = (text) => console.log(`${((Date.now() - began) / 1000).toFixed(0).padStart(6)}s  ${text}`);

// Not under /tmp: the storage of the app refuses a folder that others can write to. The name is
// one that the account of an owner can have.
const around = mkdtempSync(join(base, '.muselens-soak 심 さん 📷-'));
const folder = (name) => { mkdirSync(join(around, name), { mode: 0o700 }); return join(around, name); };
const name = `muselens-soak-${process.pid}`;
const accounts = ['soak_one', 'soak_two', 'soak_three'];
const muselens = resolve(values.muselens);
let site, server, app, second, captions;
let failed = false;
let stopping = false;
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => { stopping = true; tell('ending after this scenario'); });

/** The version of an app, as its sources say it. */
const named = (clients) => { const { client } = JSON.parse(readFileSync(join(resolve(clients), '../release.json'), 'utf8')); return `${client.version}(${client.build})`; };
const first = { clients: resolve(values.clients), engine: resolve(values.engine), muselens };
const next = values['next-clients'] ? { clients: resolve(values['next-clients']), engine: resolve(values['next-engine']), muselens: resolve(values['next-muselens']) } : first;
// Before anything begins, and not only hours later.
getsPhotosOnlyFrom(next.engine, SITE_PORT);
/** The app on a computer of its own. */
const computer = (place) => new App({ around: place, data: system.data(place), ...first, authority: site.authority, trusted: site.trusted, sitePort: SITE_PORT, patience: values.patience && Number(values.patience) });
/** It is connected to the server and signed in. */
async function joins(one, label) {
  await one.start();
  await one.connect(server, label);
  // As for a new owner: the first collection finds no sign-in and opens the page for it.
  const signIn = await one.run(['collect', accounts[0], '--wait', '--timeout', '60']);
  if (signIn.answers.at(-1)?.error?.code !== 'needs_owner') throw new Error(`the app asked for no sign-in: ${JSON.stringify(signIn.answers.at(-1))}`);
  await until('the sign-in', 60, async () => (await one.status()).signedIn === true);
  // As the owner has it: what may show a person is kept.
  await one.ask(['photo-choice', 'any_trace']);
}
/** Another computer of the owner. It is off again after the scenario that asks for it. */
async function another() {
  if (second) await second.start();
  else await joins((second = computer(folder('other'))), 'Other');
  return second;
}
/** One that is new to the server and to Instagram. The scenario starts and ends it. */
const newcomer = () => computer(folder(`new-${Date.now()}`));

try {
  tell(`seed ${values.seed}`);
  if (left) tell(`left out: ${left}`);
  site = await Instagram.start({ folder: folder('site'), port: SITE_PORT });
  server = await startServer({ folder: folder('server'), name, image: values.image, port: SERVER_PORT, profiles: accounts, muselens, room: Math.max(0, ...scenarios.map((each) => each.room ?? 0)), databaseRoom: Math.max(0, ...scenarios.map((each) => each.databaseRoom ?? 0)), disk: scenarios.some((each) => each.privileged), source: values.source, nextImage: values['next-image'], nextSource: values['next-source'] });
  await server.ready();
  await server.rules();
  app = computer(around);
  await joins(app, 'Soak');
  captions = new Captions(app);
  tell('connected');

  if (values.hours) {
    const world = { site, server, app, captions, accounts, another, newcomer, random, tell, second: () => second, next, nextName: next === first ? undefined : named(next.clients), versions: { app: named(values.clients) } };
    failed = !(await long(world, { hours: Number(values.hours), path: resolve(values.report), scenarios, seed: values.seed, stopping: () => stopping || existsSync(join(values.report, 'stop')) }));
    stopping = true;
  }
  const ends = began + Number(values.minutes) * 60_000;
  for (let round = 0; !stopping && (round < scenarios.length || Date.now() < ends); round++) {
    // Everything once in order, and then as it comes.
    const again = scenarios.filter((each) => !each.fresh);
    if (round >= scenarios.length && !again.length) break;
    const scenario = round < scenarios.length ? scenarios[round] : again[Math.floor(random() * again.length)];
    const account = accounts[round % accounts.length];
    const other = accounts[(round + 1) % accounts.length];
    tell(`${round + 1}. ${scenario.name} with ${account}: ${scenario.title}`);
    // The limits of the app stay as they are. Each scenario only begins as after some calm
    // days, or the app would rest, or go slowly because of an earlier 429, for most of the run.
    // And by day: after hours of scenarios the server is given the noon of another zone.
    await server.noon();
    await server.restedFor(25, true);
    const since = Date.now();
    await scenario.run({ site, server, app, captions, accounts, account, other, another, newcomer, random, tell });
    await second?.quit().catch(() => {});
    const { wrong, photos } = await check({ site, server });
    if (wrong.length) throw new Error(`the books are wrong:\n  ${wrong.join('\n  ')}`);
    // An engine that only rests must never be taken for one that hangs.
    const hung = (await app.logs(20_000)).filter(({ time, fields }) => Date.parse(time) >= since && /said nothing for minutes/.test(fields?.message));
    if (hung.length !== (scenario.hangs ?? 0)) throw new Error(`the app ended an engine as hanging ${hung.length} times`);
    // Over a long run it says whether the app keeps more and more.
    tell(`   ok, ${photos} photos, the app has ${await app.memory().catch(() => '?') ?? '?'} MiB in use`);
  }
  for (const line of times(await app.logs(20_000))) tell(`   ${line}`);
  if (!values.hours) tell('all passed');
} catch (error) {
  failed = true;
  tell(`FAILED  ${error.stack ?? error}`);
  if (app) console.log(JSON.stringify(await app.status().catch(() => null)));
  // Without the questions of this test itself.
  if (app) for (const line of (await app.logs(20_000).catch(() => [])).filter(({ fields }) => fields?.command !== 'app status').slice(-60)) console.log(JSON.stringify(line));
  if (server) console.log(await server.output().catch(() => ''));
} finally {
  await captions?.stop();
  await second?.quit().catch(() => {});
  await app?.quit().catch(() => app.kill()).catch(() => {});
  await site?.stop();
  if (values.keep) tell(`kept: ${around}, ${app?.data}, containers ${name}`);
  else {
    await server?.remove();
    // An update leaves a copy of the data beside it, `…-before-0.0.15`.
    const beside = [app, second].flatMap((one) => (one ? readdirSync(dirname(one.data)).filter((each) => each.startsWith(basename(one.data))).map((each) => join(dirname(one.data), each)) : []));
    for (const each of [...beside, around]) rmSync(each, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  }
}
process.exit(failed ? 1 : 0);

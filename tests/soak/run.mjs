// The whole suite against an Instagram, a server and an archive that exist only for this run:
// the real app and engine, the real server image, a disposable database. Nothing of it can reach
// Instagram, the server at home or its archive. See README.md.
//   node tests/soak/run.mjs [--scenarios collect,…] [--minutes 480] [--seed 7] [--keep]
import { mkdirSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { times } from './world/times.mjs';
import { until } from './world/waiting.mjs';
import { App } from './world/app.mjs';
import { check } from './world/books.mjs';
import { Captions } from './world/captions.mjs';
import { Instagram } from './world/instagram.mjs';
import { startServer } from './world/server.mjs';
import { system } from './world/system.mjs';

// The engine that is built with `--features soak` gets photos only from SITE_PORT.
const SERVER_PORT = 18081;
const SITE_PORT = 18443;
const here = fileURLToPath(new URL('.', import.meta.url));
const all = readdirSync(join(here, 'scenarios')).map((file) => file.replace(/\.mjs$/, '')).sort()
  .filter((name) => name !== 'captions' || system.captions);
const { values } = parseArgs({
  options: {
    scenarios: { type: 'string', default: all.join(',') },
    minutes: { type: 'string', default: '0' },
    seed: { type: 'string', default: String(Date.now() % 1_000_000) },
    engine: { type: 'string', default: join(here, '../../clients/engine/target/debug', system.program('muselens-engine')) },
    muselens: { type: 'string', default: join(here, '../../server/target/debug', system.program('muselens')) },
    image: { type: 'string', default: 'muselens-soak-server' },
    keep: { type: 'boolean', default: false },
  },
});
const scenarios = await Promise.all(
  values.scenarios.split(',').map(async (name) => ({ name, ...(await import(pathToFileURL(join(here, 'scenarios', `${name}.mjs`)).href)) })),
);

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

// Not under /tmp: the storage of the app refuses a folder that others can write to.
const around = mkdtempSync(join(process.env.MUSELENS_TEST_BASE ?? homedir(), '.muselens-soak-'));
const folder = (name) => { mkdirSync(join(around, name), { mode: 0o700 }); return join(around, name); };
const name = `muselens-soak-${process.pid}`;
const accounts = ['soak_one', 'soak_two', 'soak_three'];
const muselens = resolve(values.muselens);
let site, server, app, captions;
let failed = false;
let stopping = false;
process.on('SIGINT', () => { stopping = true; tell('ending after this scenario'); });

try {
  tell(`seed ${values.seed}`);
  site = await Instagram.start({ folder: folder('site'), port: SITE_PORT });
  server = await startServer({ folder: folder('server'), name, image: values.image, port: SERVER_PORT, profiles: accounts, muselens });
  await server.ready();
  await server.rules();
  app = new App({ around, data: join(around, 'data'), engine: resolve(values.engine), muselens, authority: site.authority, sitePort: SITE_PORT });
  captions = new Captions(app);
  await app.start();
  const { code } = await server.ask('computers', 'code', '--label', 'Soak');
  await app.ask(['connect', '--code-file', '-', '--name', 'Soak'], { input: code });
  // As for a new owner: the first collection finds no sign-in and opens the page for it.
  const first = await app.run(['collect', accounts[0], '--wait', '--timeout', '60']);
  if (first.answers.at(-1)?.error?.code !== 'needs_owner') throw new Error(`the app asked for no sign-in: ${JSON.stringify(first.answers.at(-1))}`);
  await until('the sign-in', 60, async () => (await app.status()).signedIn === true);
  // As the owner has it: what may show a person is kept.
  await app.ask(['photo-choice', 'any_trace']);
  tell('connected');

  const ends = began + Number(values.minutes) * 60_000;
  for (let round = 0; !stopping && (round < scenarios.length || Date.now() < ends); round++) {
    // Everything once in order, and then as it comes.
    const scenario = scenarios[round < scenarios.length ? round : Math.floor(random() * scenarios.length)];
    const account = accounts[round % accounts.length];
    const other = accounts[(round + 1) % accounts.length];
    tell(`${round + 1}. ${scenario.name} with ${account}: ${scenario.title}`);
    await scenario.run({ site, server, app, captions, accounts, account, other, random, tell });
    const { wrong, photos } = await check({ site, server });
    if (wrong.length) throw new Error(`the books are wrong:\n  ${wrong.join('\n  ')}`);
    tell(`   ok, ${photos} photos`);
  }
  for (const line of times(await app.logs(20_000))) tell(`   ${line}`);
  tell('all passed');
} catch (error) {
  failed = true;
  tell(`FAILED  ${error.stack ?? error}`);
  if (app) console.log(JSON.stringify(await app.status().catch(() => null)));
  if (app) for (const line of await app.logs().catch(() => [])) console.log(JSON.stringify(line));
  if (server) console.log(await server.output().catch(() => ''));
} finally {
  await captions?.stop();
  await app?.quit().catch(() => app.kill()).catch(() => {});
  await site?.stop();
  if (values.keep) tell(`kept: ${around}, containers ${name}`);
  else {
    await server?.remove();
    rmSync(around, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  }
}
process.exit(failed ? 1 : 0);

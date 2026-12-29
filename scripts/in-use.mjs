// Whether the app that runs on this computer is the one of this checkout, by its own words. They
// are what its screens show.
//   node scripts/in-use.mjs            the installed app of this computer
//   node scripts/in-use.mjs PROGRAM    the one that this `muselens` belongs to
// After an app was put into use, on the Mac by try-mac.sh, on Windows by hand after its setup. It
// waits up to five minutes until the app has reached its server, and then also says which server
// and database those are. They have versions of their own and need not be of this checkout.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const { name, client, server, database } = JSON.parse(readFileSync(new URL('../release.json', import.meta.url), 'utf8'));
const installed = () => process.platform === 'win32'
  ? join(process.env.LOCALAPPDATA ?? '', 'Programs', name, 'resources', 'helpers', 'muselens.exe')
  : `/Applications/${name}.app/Contents/Helpers/muselens`;
const program = process.argv[2] ?? installed();
const ask = (...words) => spawnSync(program, words, { encoding: 'utf8', windowsHide: true, maxBuffer: 1 << 26 });

const file = ask('--version');
assert(!file.error, `${program}: ${file.error?.message}`);
const wanted = `${client.version} (build ${client.build})`;
assert(file.stdout.includes(`client ${wanted}`), `Installed is another app than ${wanted}: ${file.stdout.trim()}`);

const until = Date.now() + Number(process.env.MUSELENS_IN_USE_WAIT ?? 300_000);
let view;
for (;;) {
  const { status, stdout } = ask('app', 'status', '--json');
  view = status === 0 ? JSON.parse(stdout) : undefined;
  if (view) assert.equal(`${view.version.replace(' 개발', '')} (build ${view.build})`, wanted, 'The app that runs is another one than this checkout.');
  if (view?.serverVersion || Date.now() > until) break;
  await new Promise((done) => setTimeout(done, 2000));
}
assert(view, `${name} does not run.`);
assert(view.serverVersion, `${name} ${wanted} runs, but has not reached its server.`);
console.log(`${name} ${wanted} runs, with server ${view.serverVersion} (build ${view.serverBuild ?? 'unknown'}) and database ${view.databaseVersion ?? 'unknown'}.`);
if (view.serverBuild !== server.build || view.databaseVersion !== database.version)
  console.log(`This checkout has server ${server.version} (build ${server.build}) and database ${database.version}.`);

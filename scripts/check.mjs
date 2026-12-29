// Runs the checks that the present change needs, and no other. On Linux, before a pull request.
//   node scripts/check.mjs                      run what the change needs
//   node scripts/check.mjs --preview            only say what would run, and why the rest would not
//   node scripts/check.mjs --base REF           compared with REF instead of the branch in release.json
//   node scripts/check.mjs engine typed         only these, also when they passed before
// Each check names the files that it reads. It is left out while those are the ones of the base, or
// the ones that it passed with before, in any checkout of this repository on this computer.
// Changes that are not committed count, too. What it cannot see is a change of the computer
// itself, for example another Docker or Node.js: name the checks then.
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const CRATES = 'server/crates/';
const under = (...starts) => (file) => starts.some((start) => file.startsWith(start));
const any = (...readers) => (file) => readers.some((reads) => reads(file));

/** The crates of the server with everything that they may use, by the layers of tidy.json. */
function withLayers(layers, names) {
  const found = new Set();
  const add = (folder) => {
    if (found.has(folder)) return;
    found.add(folder);
    layers.find(({ of }) => of === folder)?.may.filter((may) => may.startsWith(CRATES)).forEach(add);
  };
  for (const name of names) add(`${CRATES}${name}/`);
  return [...found];
}

/** Every check with the files that it reads. One of the server that is not known here reads all of the server. */
export function checks(layers, server) {
  const crates = (...names) => under(...withLayers(layers, names));
  // Documents, but for the two that a program holds against the code.
  const words = (file) => file.endsWith('.md') && !/^server\/(API|PROMISES)\.md$/.test(file);
  const but = (reads) => (file) => reads(file) && !words(file);
  // Cargo reads what every crate of the server says about itself.
  const around = (file) => file.startsWith('server/') && (/\/Cargo\.toml$/.test(file) || !under(CRATES, 'server/web/')(file));
  const of = (...names) => but(any(around, crates(...names), under('scripts/check-server.sh')));
  const screens = under('server/web/dist/');
  const everything = but(any(under('server/', 'clients/shared/', 'clients/desktop/src/', 'scripts/check-server.sh'), (file) => /^[^/]+$/.test(file)));
  const contracts = under('server/generated/', 'server/contracts/', 'release.json');
  const database = of('postgres');
  const photos = any(of('http'), screens);
  const known = {
    tidy: () => true,
    typed: photos, media: photos, arrivals: photos, before: photos, byhand: photos, crowd: photos, cuts: photos, slides: photos,
    plans: of('postgres', 'ops'), sync: of('ops'), operators: of('ops'), backup: of('ops'),
    update: any(of('ops'), under('scripts/try-server.sh')),
    zips: but(any(under('server/', 'scripts/'), (file) => /^[^/]+$/.test(file))),
    ...Object.fromEntries(['changes', 'directory', 'identity', 'markers', 'observation', 'restore', 'rules', 'runtime', 'setup', 'tables'].map((name) => [name, database])),
  };
  const app = any(under('clients/', 'ui/', 'server/web/', 'scripts/', 'functions.oxlintrc.json'), contracts, under('server/crates/cli/app-commands.txt', 'server/crates/logs/src/fields.rs', 'server/crates/core/src/account-names.json'));
  const compiled = but(any(under('clients/', 'ui/', 'scripts/', 'tests/', 'server/web/', 'server/Cargo.', 'server/rust-toolchain.toml'), contracts, crates('cli', 'logs', 'release', 'contract-gen'), (file) => /^[^/]+\.(toml|json)$/.test(file)));
  return [
    ...server.map((name) => ({ name, reads: known[name] ?? everything, server: true })),
    { name: 'scripts', reads: () => true, run: ['bash', '-c', 'node --test scripts/*.test.mjs'] },
    { name: 'ui', reads: but(any(under('ui/', 'clients/desktop/src/'), contracts)), folder: 'ui', run: ['npm', 'test'] },
    { name: 'web', reads: but(any(under('server/web/', 'ui/', 'server/crates/cli/'), contracts)), folder: 'server/web', run: ['npm', 'test'] },
    { name: 'app', reads: but(app), folder: 'clients/desktop', run: ['npm', 'test'] },
    { name: 'captions', reads: but(any(under('clients/caption-engine/', 'clients/shared', 'server/contracts/', 'server/Cargo.'), crates('core'))), folder: 'clients/caption-engine', run: ['bash', '-c', 'cargo fmt --check && cargo test --locked --all-features --no-fail-fast'] },
    { name: 'engine', reads: but(any(under('clients/', 'tests/', 'server/contracts/', 'server/generated/', 'server/Cargo.'), crates('core', 'logs', 'release'))), folder: 'clients/engine', run: ['bash', '-c', 'umask 077; cargo fmt --check && cargo test --locked --no-fail-fast'] },
    { name: 'windows', reads: compiled, run: ['bash', 'scripts/check-windows.sh'] },
    { name: 'mac', reads: compiled, run: ['bash', 'scripts/check-mac.sh'] },
  ];
}

/** What a check would see: one number for the files that it reads, with their contents. */
export function seen(check, files) {
  const sum = createHash('sha256').update(`${check.name}\n${JSON.stringify(check.run ?? '')}\n`);
  for (const [file, content] of files) if (check.reads(file)) sum.update(`${file}\0${content}\n`);
  return sum.digest('hex');
}

/** What has to run, and why the others do not. */
export function choose(all, now, base, passed) {
  return all.map((check) => {
    const number = seen(check, now);
    // These take seconds and look at every file.
    const always = check.name === 'tidy' || check.name === 'scripts';
    const why = passed(number) ? 'passed with these files' : !always && number === seen(check, base) ? 'not touched' : undefined;
    return { check, number, why };
  });
}

/** The names of the checks of the server that its script said are done well. */
export function done(names, said) {
  const lines = said.split('\n').map((line) => /^(ok|FAILED) +(\S+) \(/.exec(line)).filter(Boolean);
  const of = (name) => lines.filter(([, , one]) => one === name || one.startsWith(`${name}:`));
  return names.filter((name) => of(name).length && of(name).every(([, end]) => end === 'ok'));
}

async function main() {
  const root = fileURLToPath(new URL('../', import.meta.url));
  const git = (args, env) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 28, env: { ...process.env, ...env } }).trim();
  const wrong = (text) => { console.error(text); process.exit(2); };
  const usage = 'check.mjs [--preview] [--base REF] [CHECK ...]';
  const names = [];
  let preview = false, base = `origin/${JSON.parse(readFileSync(join(root, 'release.json'), 'utf8')).branch}`;
  const args = process.argv.slice(2);
  while (args.length) {
    const word = args.shift();
    if (word === '--preview') preview = true;
    else if (word === '--base' && args.length) base = args.shift();
    else if (word.startsWith('-')) wrong(usage);
    else names.push(word);
  }
  if (process.platform !== 'linux') wrong('This runs on Linux. On a Mac: scripts/try-mac.sh');

  // The files as they lie here, committed or not, without touching what is staged.
  const folder = mkdtempSync(join(tmpdir(), 'muselens-check-'));
  process.on('exit', () => rmSync(folder, { recursive: true, force: true }));
  const list = (tree) => git(['-c', 'core.quotePath=false', 'ls-tree', '-r', '-z', tree]).split('\0').filter(Boolean).map((line) => {
    const [about, file] = line.split('\t');
    return [file, about];
  });
  const present = () => {
    const index = join(folder, 'index');
    copyFileSync(resolve(root, git(['rev-parse', '--git-path', 'index'])), index);
    git(['add', '--all'], { GIT_INDEX_FILE: index });
    return list(git(['write-tree'], { GIT_INDEX_FILE: index }));
  };
  let start;
  try { start = git(['merge-base', 'HEAD', base]); } catch { wrong(`There is no ${base} here: git fetch origin`); }

  const { layers } = JSON.parse(readFileSync(join(root, 'scripts/tidy.json'), 'utf8'));
  const server = execFileSync('bash', [join(root, 'scripts/check-server.sh'), 'list'], { encoding: 'utf8' }).trim().split('\n');
  const all = checks(layers, server);
  const unknown = names.filter((name) => !all.some((check) => check.name === name));
  if (unknown.length) wrong(`No such check: ${unknown.join(', ')}. There are: ${all.map(({ name }) => name).join(' ')}`);

  // Beside the objects, so that every checkout of the repository finds them.
  const records = join(realpathSync(resolve(root, git(['rev-parse', '--git-common-dir']))), 'muselens-checks');
  mkdirSync(records, { recursive: true });
  const chosen = choose(all, present(), list(start), (number) => existsSync(join(records, number)))
    .map((one) => (names.length ? { ...one, why: names.includes(one.check.name) ? undefined : 'not named' } : one));
  const todo = chosen.filter(({ why }) => !why);
  for (const why of new Set(chosen.map((one) => one.why).filter(Boolean)))
    if (why !== 'not named') console.log(`Left out, ${why}: ${chosen.filter((one) => one.why === why).map(({ check }) => check.name).join(' ')}`);
  console.log(todo.length ? `${preview ? 'Would run' : 'Runs'}: ${todo.map(({ check }) => check.name).join(' ')}` : 'Nothing has to run.');
  if (preview || !todo.length) return;

  // Written down only while the files are still those that the check began with.
  const keep = (good) => {
    const files = present();
    for (const { check, number } of good) {
      if (seen(check, files) === number) writeFileSync(join(records, number), `${check.name} ${new Date().toISOString()}\n`);
      else console.log(`${check.name}: its files changed meanwhile, so this does not count.`);
    }
  };
  // One build folder for the server and one for the app: together they would build each other again.
  const { CARGO_TARGET_DIR: _, ...plain } = process.env;
  const failed = [];
  const run = ([program, ...rest], { cwd, env, show }) => new Promise((end) => {
    const child = spawn(program, rest, { cwd, env, stdio: ['ignore', 'pipe', 'pipe'] });
    let said = '';
    for (const stream of [child.stdout, child.stderr]) stream.on('data', (piece) => {
      said += piece;
      if (show) process.stdout.write(piece);
    });
    child.on('error', (error) => { said += error.message; end({ code: 1, said }); });
    child.on('close', (code) => end({ code: code ?? 1, said }));
  });
  for (const one of todo.filter(({ check }) => !check.server)) {
    const { check } = one;
    const began = Date.now();
    const { code, said } = await run(check.run, { cwd: join(root, check.folder ?? '.'), env: plain });
    const seconds = Math.round((Date.now() - began) / 1000);
    if (code === 0) { console.log(`ok      ${check.name} (${seconds}s)`); keep([one]); continue; }
    failed.push(check.name);
    const file = join(tmpdir(), `check-${check.name}.txt`);
    writeFileSync(file, said);
    console.log(`FAILED  ${check.name} (${seconds}s): ${file}`);
  }
  const mine = todo.filter(({ check }) => check.server);
  if (mine.length) {
    const { said } = await run(['bash', 'scripts/check-server.sh', ...mine.map(({ check }) => check.name)], { cwd: root, env: process.env, show: true });
    const good = done(mine.map(({ check }) => check.name), said);
    keep(mine.filter(({ check }) => good.includes(check.name)));
    failed.push(...mine.map(({ check }) => check.name).filter((name) => !good.includes(name)));
  }
  if (!failed.length) return console.log('ALL OK');
  console.log(`Again, only these: node scripts/check.mjs ${failed.join(' ')}`);
  process.exitCode = 1;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main();

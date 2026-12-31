// Runs the checks that the present change needs, and no other. On Linux, before a pull request.
//   node scripts/check.mjs                      run what the change needs
//   node scripts/check.mjs --preview            only say what would run, and why the rest would not
//   node scripts/check.mjs --base REF           compared with REF instead of the branch in release.json
//   node scripts/check.mjs --all                everything that has not passed with these files, for
//                                               example before something is published
//   node scripts/check.mjs engine typed         only these, also when they passed before
// Each check knows the files that it reads: for the server and the engine module by module, from the
// paths in the code (uses.mjs). What all share runs everything: core, the contracts, the database. A check is left out while those are the ones of the base, or
// the ones that it passed with before, in any checkout of this repository on this computer.
// The numbers of a version and what is new in it are no change: the program that shows them is built
// by `app`, name it for that. Changes that are not committed count, too. What it cannot see is a change of the computer
// itself, for example another Docker or Node.js: name the checks then.
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { closure, moduleOf, modules, TESTS } from './uses.mjs';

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

/** What the tests of the server and of the engine reach, module by module: read from the code itself. */
export function reach(files) {
  const crates = { engine: 'clients/engine/src', caption_engine: 'clients/caption-engine/src' };
  const all = new Map(files);
  const targets = {};
  for (const file of files.keys()) {
    const [, name, rest] = /^server\/crates\/([\w-]+)\/(.+)$/.exec(file) ?? [];
    if (!name) continue;
    crates[name.replaceAll('-', '_')] = `${CRATES}${name}/src`;
    const [, target, main] = /^tests\/(\w+)(\/main)?\.rs$/.exec(rest) ?? [];
    if (!target) continue;
    const folder = `${CRATES}${name}/tests`;
    const key = `${name}:${target}`;
    if (main) { crates[key] = `${folder}/${target}`; targets[key] = under(`${folder}/${target}/`); continue; }
    // A file with what it takes in from beside it counts as one.
    const mine = [target, ...[...files.get(file).matchAll(/^\s*mod (\w+);/gm)].map(([, one]) => one)];
    targets[key] = (one) => mine.some((own) => one === `${folder}/${own}.rs` || one.startsWith(`${folder}/${own}/`));
    crates[key] = `:${key}`;
    all.set(`:${key}/lib.rs`, [...files].filter(([one]) => one.endsWith('.rs') && targets[key](one)).map(([, text]) => text).join('\n'));
  }
  const graph = modules(crates, all);
  const inside = (start) => [...graph.keys()].filter((name) => name === start || name.startsWith(`${start}/`));
  // Files and folders that the code names by their path, from itself or from its crate.
  const folders = new Set([...files.keys()].flatMap((file) => file.split('/').map((_, at, way) => way.slice(0, at).join('/'))).filter(Boolean));
  const named = new Map();
  for (const [file, text] of files) {
    const own = /^(?:server\/crates|clients)\/[\w-]+(?=\/.*\.rs$)/.exec(file)?.[0];
    if (!own) continue;
    const paths = [
      ...[...text.matchAll(/(?:\binclude_(?:str|bytes)!\(\s*|(?=")(?="\.\.\/))"([^"\n]+)"/g)].map(([, path]) => join(dirname(file), path)),
      ...[...text.matchAll(/"CARGO_MANIFEST_DIR"\)\)?((?:\s*\.join\(\s*"[^"]*"\s*,?\s*\))+)/g)].map(([, chain]) => join(own, ...[...chain.matchAll(/"([^"]*)"/g)].map(([, path]) => path))),
    ];
    const found = paths.filter((path) => files.has(path) || folders.has(path));
    named.set(file, found);
  }
  /** What a list of modules reads. The shared rules of core are read by all. */
  const reads = (starts, tests = true) => {
    const used = closure(graph, starts, tests);
    const near = [...new Set([...used].map((name) => name.split('/')[0]))];
    const beside = near.filter((name) => crates[name].endsWith('/src')).map((name) => crates[name].slice(0, -'src'.length));
    const mine = (file) => {
      const own = moduleOf(crates, file, all);
      if (own && !own.includes(':')) return (file.startsWith(`${CRATES}core/`) || used.has(own)) && (tests && starts.includes(own) || !TESTS.test(file));
      if (near.some((name) => targets[name]?.(file))) return !own || used.has(own);
      return beside.some((folder) => file.startsWith(folder) && !file.startsWith(`${folder}tests/`));
    };
    const more = [...new Set([...named].filter(([file]) => mine(file)).flatMap(([file, found]) => {
      const own = moduleOf(crates, file, all);
      // Whole folders are what a test looks through, not what the program needs.
      return found.filter((path) => files.has(path) || !own || tests && starts.includes(own));
    }))];
    return (file) => mine(file) || more.some((one) => file === one || file.startsWith(`${one}/`));
  };
  // The tests with a database, as compact-socket.mjs starts them.
  const suites = {};
  const socket = files.get('server/tests/compact-socket.mjs') ?? '';
  for (const [, name = 'typed', list] of socket.matchAll(/(?:'--(\w+)' \?|\] :) \[\n([^]*?)\n {2}(?=\])/g))
    for (const [, line] of list.matchAll(/^ *\[('-p'.*)\],$/gm)) {
      const words = [...line.matchAll(/'([^']*)'/g)].map(([, word]) => word);
      const crate = words[1].replace('muselens-', '');
      const at = words.indexOf('--test');
      const target = at < 0 ? crate : `${crate}:${words[at + 1]}`;
      const [first, second] = (words[words.indexOf('--') - 1] ?? '').split('::');
      const start = [`${target}/${first}/${second}`, `${target}/${first}`].find((one) => graph.has(one));
      const suite = name === 'typed' ? `typed:${words[at < 0 ? words.indexOf('--') - 1 : at + 1]}` : name;
      (suites[suite] ??= []).push(...(start ? [start] : inside(target)));
    }
  const names = Object.keys(crates).filter((name) => crates[name].startsWith(CRATES) && crates[name].endsWith('/src'));
  const parts = [...new Set(inside('engine').filter((name) => name.includes('/')).map((name) => name.split('/')[1]))];
  return {
    ...Object.fromEntries(Object.entries(suites).map(([name, starts]) => [name, reads(starts)])),
    ...Object.fromEntries(names.map((name) => [`tests:${name.replaceAll('_', '-')}`, reads([...inside(name), ...Object.keys(targets).filter((one) => one.startsWith(`${name}:`)).flatMap(inside)])])),
    ...Object.fromEntries(parts.map((name) => [`engine:${name}`, reads(inside(`engine/${name}`))])),
    // The program alone.
    ops: reads(inside('ops'), false),
  };
}

/** The scripts in server/tests that a check of the server starts, and those that they name. */
function scripts(files, name) {
  const start = new RegExp(`^ {4}${name}\\) .*(?:\\n(?! {4}\\S).*)*`, 'm').exec(files.get('scripts/check-server.sh'))?.[0] ?? 'compact-library.sh';
  const found = new Set();
  const look = (text) => {
    for (const [file, more] of files) if (file.startsWith('server/tests/') && !found.has(file) && text.includes(file.split('/').at(-1))) { found.add(file); look(more); }
  };
  look(start.includes('$library') ? `${start} compact-library.sh` : start);
  return (file) => found.has(file);
}

/** Every check with the files that it reads. One of the server that is not known here reads all of the server. */
export function checks(layers, server, files) {
  const reached = reach(files);
  const crates = (...names) => under(...withLayers(layers, names));
  // Documents, but for the two that a program holds against the code.
  const words = (file) => file.endsWith('.md') && !/^server\/(API|PROMISES)\.md$/.test(file);
  const but = (reads) => (file) => reads(file) && !words(file);
  // Cargo reads what every crate of the server says about itself.
  const around = (file) => file.startsWith('server/') && (/\/Cargo\.toml$/.test(file) || !under(CRATES, 'server/web/', 'server/tests/')(file));
  const of = (name, reads) => but(any(around, reads, scripts(files, name), under('scripts/check-server.sh')));
  // They have tests of their own, and the server only hands them out.
  const screens = under('server/web/dist/');
  const everything = but(any(under('server/', 'clients/shared/', 'clients/desktop/src/', 'scripts/check-server.sh'), (file) => /^[^/]+$/.test(file)));
  // The screens read the Korean of the words of core from the catalog itself.
  const contracts = under('server/generated/', 'server/contracts/', 'server/crates/language/ko/', 'release.json');
  const known = {
    tidy: () => true,
    plans: of('plans', crates('postgres', 'ops')), backup: of('backup', reached.ops),
    first: of('first', reached.ops), commands: of('commands', crates('cli', 'http')),
    update: any(of('update', reached.ops), under('scripts/try-server.sh')),
    zips: of('zips', under('scripts/keep-code.sh', 'server/Cargo.', 'clients/engine/Cargo.')),
    ...Object.fromEntries(['changes', 'directory', 'identity', 'markers', 'observation', 'restore', 'rules', 'runtime', 'setup', 'tables'].map((name) => [name, of(name, crates('postgres'))])),
    ...Object.fromEntries(Object.keys(reached).filter((name) => server.includes(name)).map((name) => [name, of(name, (file) => reached[name](file) && !screens(file))])),
  };
  // What comes in pieces: the suites with a database, and the ordinary tests of each crate.
  const pieces = (name) => Object.keys(reached).filter((one) => one.startsWith(`${name}:`));
  const piece = (name) => ({ name, reads: any(of(name, reached[name]), contracts), server: true });
  const app = any(under('clients/', 'ui/', 'server/web/', 'scripts/', 'functions.oxlintrc.json'), contracts, under('server/crates/cli/app-commands.txt', 'server/crates/logs/src/fields.rs', 'server/crates/core/src/account-names.json', 'server/crates/core/src/base/features.rs'));
  const compiled = but(any(under('clients/', 'ui/', 'scripts/', 'tests/', 'server/web/', 'server/Cargo.', 'server/rust-toolchain.toml'), contracts, crates('cli', 'logs', 'release', 'contract-gen'), (file) => /^[^/]+\.(toml|json)$/.test(file)));
  const engine = but(any((file) => file.startsWith('clients/engine/') && !file.startsWith('clients/engine/src/'), under('clients/shared/', 'clients/caption-engine/Cargo.toml', 'tests/soak/helpers/', 'server/contracts/', 'server/generated/', 'server/Cargo.'), (file) => /^server\/crates\/(?:core|language|logs|release)\/Cargo\.toml$/.test(file)));
  // The tests in the sources by the parts that were chosen, and those beside them.
  const tested = (names) => {
    const parts = names.map((name) => name.slice('engine:'.length)).filter((name) => name !== 'whole');
    const all = parts.length === pieces('engine').length;
    return ['bash', '-c', ['umask 077; cargo fmt --check', ...(parts.length ? [`cargo test --locked --no-fail-fast --lib --bins -- ${all ? '' : parts.map((name) => `${name}::`).join(' ')}`] : []), ...(names.includes('engine:whole') ? [`cargo test --locked --no-fail-fast --test '*'`] : [])].join(' && ')];
  };
  return [
    ...server.flatMap((name) => (pieces(name).length ? pieces(name).map(piece) : [{ name, reads: known[name] ?? everything, server: true }])),
    { name: 'scripts', reads: () => true, run: ['bash', '-c', 'node --test $(ls scripts/*.test.mjs | grep -v /publish)'] },
    // It takes minutes, and builds the program that signs.
    { name: 'publish', reads: but(any(under('scripts/', 'release.json', 'server/Cargo.'), crates('release'))), run: ['node', '--test', 'scripts/publish.test.mjs'] },
    { name: 'ui', reads: but(any(under('ui/', 'clients/desktop/src/'), contracts)), folder: 'ui', run: ['npm', 'test'] },
    { name: 'web', reads: but(any(under('server/web/', 'ui/', 'server/crates/cli/'), contracts, (file) => file === 'server/crates/core/data/default_configuration.json')), folder: 'server/web', run: ['npm', 'test'] },
    { name: 'app', reads: but(app), folder: 'clients/desktop', run: ['npm', 'test'] },
    { name: 'captions', reads: but(any(under('clients/caption-engine/', 'clients/shared', 'server/contracts/', 'server/Cargo.'), crates('core'))), folder: 'clients/caption-engine', run: ['bash', '-c', 'cargo fmt --check && cargo test --locked --all-features --no-fail-fast'] },
    ...pieces('engine').map((name) => ({ name, reads: any(reached[name], engine), folder: 'clients/engine', run: tested })),
    { name: 'engine:whole', reads: any((file) => file.startsWith('clients/engine/src/') && !TESTS.test(file), (file) => /^clients\/[^/]+\/(?:Cargo|package)[\w-]*\.\w+$/.test(file), engine), folder: 'clients/engine', run: tested },
    { name: 'windows', reads: compiled, run: ['bash', 'scripts/check-windows.sh'] },
    { name: 'mac', reads: compiled, run: ['bash', 'scripts/check-mac.sh'] },
  ];
}

const NUMBERS = {
  'Cargo.toml': [/^(version = ")[\d.]+(?=")/gm],
  'Cargo.lock': [/^(name = "muselens-[^"]+"\nversion = ")[\d.]+(?=")/gm],
  'package.json': [/^( {2}"version": ")[\d.]+(?=")/gm],
  // Its own version stands twice before the packages of others.
  'package-lock.json': [/^( {2}"version": ")[\d.]+(?=")/gm, /^( {4}"": \{\n {6}"name": "[^"]+",\n {6}"version": ")[\d.]+(?=")/gm],
  'product.rs': [/^(pub const (?:CLIENT|SERVER)_(?:VERSION|BUILD): [&\w]+ = "?)[\d.]+/gm],
  'release.ts': [/^(export const CLIENT_(?:VERSION|BUILD) = '?)[\d.]+/gm, /^(export const CLIENT_NOTES = \{)[^]*?(?=\n\};$)/gm],
  'version.mjs': [/^(export const \w+ = ')[\d.]+(?=';)/gm],
  'release.json': [/^( {2}"stage": ")[\d.]+/gm, /^( {4}"version": ")[\d.]+/gm, /^( {4}"build": )\d+/gm, /^( {4}"notes(?:_en)?": \[)[^]*?(?=\n? *\])/gm],
};
/** The files that release.mjs writes the numbers and the notes into. */
export const numbered = (file) => Object.hasOwn(NUMBERS, file.split('/').at(-1));
/** Such a file without them: another number is no other code. Whether they are right, release.mjs looks. */
export const plainly = (file, text) => NUMBERS[file.split('/').at(-1)].reduce((left, one) => left.replace(one, '$1'), text);

/** What a check would see: one number for the files that it reads, with their contents. */
export function seen(check, files) {
  const sum = createHash('sha256').update(`${check.name}\n${check.run ?? ''}\n`);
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

/** The same checks with one name for those of which all pieces are there: `typed` for every `typed:…`. */
export function short(names, all) {
  const whole = (kind) => all.every(({ name }) => !name.startsWith(`${kind}:`) || names.includes(name));
  return [...new Set(names.map((name) => { const [kind, piece] = name.split(':'); return piece !== undefined && whole(kind) ? kind : name; }))];
}

/** Which files check.mjs looks into, to see what uses what. */
export const readable = (file) => /\.(rs|mjs|sh)$/.test(file);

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
  const usage = 'check.mjs [--preview] [--all | --base REF] [CHECK ...]';
  const names = [];
  let preview = false, whole = false, base = `origin/${JSON.parse(readFileSync(join(root, 'release.json'), 'utf8')).branch}`;
  const args = process.argv.slice(2);
  while (args.length) {
    const word = args.shift();
    if (word === '--preview') preview = true;
    else if (word === '--all') whole = true;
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
    return [file, numbered(file) ? plainly(file, git(['cat-file', 'blob', about.split(' ')[2]])) : about];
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
  const now = present();
  const all = checks(layers, server, new Map(now.map(([file]) => [file, readable(file) ? readFileSync(join(root, file), 'utf8') : ''])));
  const meant = (check) => names.some((name) => check.name === name || check.name.startsWith(`${name}:`));
  const unknown = names.filter((name) => !all.some((check) => check.name === name || check.name.startsWith(`${name}:`)));
  if (unknown.length) wrong(`No such check: ${unknown.join(', ')}. There are: ${short(all.map(({ name }) => name), all).join(' ')}`);

  // Beside the objects, so that every checkout of the repository finds them.
  const records = join(realpathSync(resolve(root, git(['rev-parse', '--git-common-dir']))), 'muselens-checks');
  mkdirSync(records, { recursive: true });
  const chosen = choose(all, now, whole ? [] : list(start), (number) => existsSync(join(records, number)))
    .map((one) => (names.length ? { ...one, why: meant(one.check) ? undefined : 'not named' } : one));
  const todo = chosen.filter(({ why }) => !why);
  for (const why of new Set(chosen.map((one) => one.why).filter(Boolean)))
    if (why !== 'not named') console.log(`Left out, ${why}: ${short(chosen.filter((one) => one.why === why).map(({ check }) => check.name), all).join(' ')}`);
  console.log(todo.length ? `${preview ? 'Would run' : 'Runs'}: ${short(todo.map(({ check }) => check.name), all).join(' ')}` : 'Nothing has to run.');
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
  // The parts of the engine go together, so that it is built once.
  const mine = todo.filter(({ check }) => !check.server);
  for (const group of Map.groupBy(mine, ({ check }) => check.name.split(':')[0]).values()) {
    const [{ check }] = group, parts = group.map((one) => one.check.name);
    const name = short(parts, all).join(' ');
    const began = Date.now();
    const { code, said } = await run(typeof check.run === 'function' ? check.run(parts) : check.run, { cwd: join(root, check.folder ?? '.'), env: plain });
    const seconds = Math.round((Date.now() - began) / 1000);
    if (code === 0) { console.log(`ok      ${name} (${seconds}s)`); keep(group); continue; }
    failed.push(name);
    const file = join(tmpdir(), `check-${check.name.split(':')[0]}.txt`);
    writeFileSync(file, said);
    console.log(`FAILED  ${name} (${seconds}s): ${file}`);
  }
  const theirs = todo.filter(({ check }) => check.server);
  if (theirs.length) {
    const asked = short(theirs.map(({ check }) => check.name), all);
    const { said } = await run(['bash', 'scripts/check-server.sh', ...asked], { cwd: root, env: process.env, show: true });
    const good = done(asked, said);
    keep(theirs.filter(({ check }) => good.some((name) => check.name === name || check.name.startsWith(`${name}:`))));
    failed.push(...asked.filter((name) => !good.includes(name)));
  }
  if (!failed.length) return console.log('ALL OK');
  console.log(`Again, only these: node scripts/check.mjs ${failed.join(' ')}`);
  process.exitCode = 1;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main();

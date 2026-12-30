// Finds known holes in the packages that this repository names in its lock files.
//   node scripts/dependencies.mjs               every one that has no reason below
//   node scripts/dependencies.mjs --since REF   only those that REF does not have already
// Needs cargo-audit, cargo and npm, and reads the public lists of holes from the network. A pull
// request answers only for what it brings in itself: what others found out since is for the weekly run.
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));

/** Holes that do not reach us, each with its reason. A package in `unbuilt` must stay out of the build. */
export const EXCEPTIONS = [
  { file: 'server/Cargo.lock', hole: 'RUSTSEC-2023-0071', unbuilt: 'rsa', why: 'sqlx names it for MySQL, which we do not use: it is never built.' },
  { file: 'server/Cargo.lock', hole: 'RUSTSEC-2026-0459', unbuilt: 'libsqlite3-sys', why: 'sqlx names it for SQLite, which the server does not use: it is never built.' },
];

/** What `cargo audit --json` says of one lock file. Its warnings, such as an unkept package, are no holes. */
export const ofCargo = (file, report) =>
  report.vulnerabilities.list.map((one) => ({ file, package: one.package.name, hole: one.advisory.id }));

/** What `npm audit --json` says of one lock file, without what npm itself calls low or moderate. */
export const ofNpm = (file, report) =>
  Object.values(report.vulnerabilities).flatMap(({ via }) =>
    via
      .filter((one) => ['high', 'critical'].includes(one.severity))
      .map((one) => ({ file, package: one.name, hole: one.url.split('/').at(-1) })));

/** The holes to say, once each: without those of before and those that have a reason. */
export function open(now, before = [], exceptions = EXCEPTIONS) {
  const key = ({ file, package: name, hole }) => `${file}: ${name} ${hole}`;
  const known = new Set(before.map(key));
  const excused = ({ file, hole }) => exceptions.some((one) => one.file === file && one.hole === hole);
  return [...new Set(now.filter((one) => !excused(one)).map(key))].filter((one) => !known.has(one)).sort();
}

function json(program, args, folder) {
  const { stdout, stderr, error } = spawnSync(program, args, { cwd: folder, encoding: 'utf8', maxBuffer: 2 ** 28 });
  let said;
  try { said = JSON.parse(stdout); } catch { /* It says why on the other line. */ }
  // Both end with an error where they find a hole, and npm also answers a failure with JSON.
  if (!said?.vulnerabilities) throw new Error(`${program} could not read the list: ${error?.message ?? (stderr || stdout).trim()}`);
  return said;
}

const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 28 });

/** The holes in the lock files of one commit, or of the files as they are now. */
function holes(ref) {
  const names = (ref ? git('ls-tree', '-r', '--name-only', ref) : git('ls-files')).trim().split('\n');
  const found = [];
  for (const file of names.filter((name) => /(^|\/)(Cargo|package-lock)\.(lock|json)$/.test(name))) {
    const folder = ref ? mkdtempSync(join(tmpdir(), 'dependencies-')) : join(root, dirname(file));
    try {
      if (ref) {
        mkdirSync(folder, { recursive: true });
        const beside = file.endsWith('.json') ? [file, join(dirname(file), 'package.json')] : [file];
        for (const one of beside) writeFileSync(join(folder, one.split('/').at(-1)), git('show', `${ref}:${one}`));
      }
      found.push(...(file.endsWith('.lock')
        ? ofCargo(file, json('cargo-audit', ['audit', '--json', '--file', 'Cargo.lock'], folder))
        : ofNpm(file, json('npm', ['audit', '--package-lock-only', '--json'], folder))));
    } finally {
      if (ref) rmSync(folder, { recursive: true });
    }
  }
  return found;
}

/** Exceptions whose reason is no longer true: the package is built now. */
function stale() {
  return EXCEPTIONS.filter(({ file, unbuilt }) =>
    execFileSync('cargo', ['tree', '--locked', '--workspace', '--all-features', '--target', 'all', '--invert', unbuilt], {
      cwd: join(root, dirname(file)), encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'],
    }).trim()).map(({ file, unbuilt }) => `${file}: ${unbuilt} is built now, so its exception in scripts/dependencies.mjs is wrong`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [option, ref, ...more] = process.argv.slice(2);
  if (more.length || (option && (option !== '--since' || !ref))) {
    console.error('node scripts/dependencies.mjs [--since REF]');
    process.exit(2);
  }
  const wrong = [...open(holes(), ref ? holes(ref) : []), ...stale()];
  for (const one of wrong) console.log(one);
  console.log(wrong.length ? 'Take the version without the hole, or write in EXCEPTIONS why it does not reach us.' : 'No known holes');
  process.exitCode = wrong.length ? 1 : 0;
}

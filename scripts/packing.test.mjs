// The scripts that make the app for a Mac and for Windows do not run on Linux, where most changes
// are made. So a file that moved would be missed only when an app is packed. This holds every
// path that they name from the repository against the files that are there.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join, normalize } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const PACKING = /^(?:clients\/(?:mac|windows)\/.+\.(?:mjs|sh|ps1|txt)|clients\/desktop\/scripts\/.+\.mjs|scripts\/(?:release-\w+|try-mac)\.(?:sh|ps1))$/;
// What is made or fetched while the app is packed.
const MADE = /(?:^|\/)(?:node_modules|out|target|\.native)(?:\/|$)/;
const WORD = String.raw`(?:'[^']*'|"[^"$]*"|[$\w]+)`;

/** The paths from the repository in one script: those that begin at its own place, also through names. */
export function named(file, text) {
  const here = dirname(file);
  // `source` is a copy of the repository, in try-mac.sh and in the test of an update.
  const known = new Map([['PSScriptRoot', here], ['source', '.']]);
  const plain = text
    .replaceAll('dirname(fileURLToPath(import.meta.url))', `'/${here}'`)
    .replace(/fileURLToPath\(new URL\('([^']*)', import\.meta\.url\)\)/g, (_, path) => `'/${join(here, path)}'`)
    .replace(/\$\(cd "\$\(dirname "\$0"\)(\/[./]*)?" && pwd -P\)/g, (_, path = '') => `'/${join(here, path)}'`)
    .replaceAll('${CMAKE_CURRENT_SOURCE_DIR}', `/${here}`)
    .replace(/Split-Path (?:-Parent |-LiteralPath )?(\$\w+)/g, "Join-Path $1 '..'");
  /** The value of a word, when it begins in the repository or says no name. */
  const value = (word) => (/^['"]/.test(word) ? word.slice(1, -1) : known.get(word.replace('$', '')));
  const whole = (words) => {
    const parts = words.map(value);
    if (parts.includes(undefined)) return undefined;
    const first = /^['"]/.test(words[0]) ? (parts[0].startsWith('/') ? parts[0].slice(1) : undefined) : parts[0];
    return first === undefined ? undefined : normalize(join('.', first, ...parts.slice(1)));
  };
  const call = new RegExp(String.raw`\b(?:join|resolve|dirname)\(\s*(${WORD}(?:\s*,\s*${WORD})*)\s*,?\s*\)|\(?Join-Path (${WORD}) (${WORD})\)?`, 'g');
  const words = (one) => one.match(new RegExp(WORD, 'g'));
  const found = new Set();
  // What a script takes in from beside itself, and what it names after going one folder up.
  for (const [, path] of text.matchAll(/^(?:(?:import |\}).*from '|add_subdirectory\()(\.\.?\/[^'\s)]+)/gm)) found.add(join(here, path));
  if (/^cd "\$\(dirname "\$0"\)\/\.\."$/m.test(text)) for (const [, path] of text.matchAll(/[\s"]((?:\.\.\/)+\w[\w./-]*)/g)) found.add(join(here, '..', path));
  // A name can stand on another one, so once more until nothing is new.
  for (let before = -1, step = plain; before !== known.size + found.size;) {
    before = known.size + found.size;
    step = step.replace(call, (all, list, from, more) => {
      const path = whole(list ? words(list) : [from, more]);
      if (path === undefined) return all;
      const end = all.startsWith('dirname') ? dirname(path) : path;
      found.add(end);
      return `'/${end}'`;
    });
    for (const [, name, path] of step.matchAll(/(?:^|[\s,;$])(\w+)\s*=\s*['"]\/((?!\/)[^'"$\n]*)['"]/gm)) known.set(name, path.replace(/\/$/, '') || '.');
    // "$name/more" in a shell, "${NAME}/more" for CMake.
    step = step.replace(/"\$\{?(\w+)\}?(\/[\w./-]+)"/g, (all, name, more) => {
      if (!known.has(name)) return all;
      const path = normalize(join(known.get(name), more));
      found.add(path);
      return `"/${path}"`;
    });
  }
  return [...found].filter((path) => path !== '.' && !path.startsWith('..') && !MADE.test(path));
}

test('what the packing of the app reads from the repository is there', () => {
  const files = execFileSync('git', ['-C', root, 'ls-files', '--cached', '--others', '--exclude-standard'], { encoding: 'utf8' }).trim().split('\n');
  const there = new Set(files.flatMap((file) => file.split('/').map((_, at, way) => way.slice(0, at + 1).join('/'))));
  const all = files.filter((file) => PACKING.test(file)).flatMap((file) => named(file, readFileSync(join(root, file), 'utf8')).map((path) => ({ file, path })));
  const missing = all.filter(({ path }) => !there.has(path)).map(({ file, path }) => `${file} names ${path}`);
  assert.deepEqual(missing, []);
  // It still understands how these scripts say where things are.
  for (const path of ['server/crates/core/src/captions/clip/LICENSE', 'clients/shared/Assets/AppIcon.iconset', 'clients/engine/Cargo.toml',
    'clients/shared/Resources/native-processing.json', 'clients/caption-engine/Cargo.toml', 'clients/shared-processing', 'clients/desktop/tests/next.mjs', 'scripts/commit.sh', 'release.json'])
    assert(all.some((one) => one.path === path), path);
});

test('a path to a file that moved is found in each kind of script', () => {
  const js = "const app = fileURLToPath(new URL('..', import.meta.url));\nconst top = join(app, '..', '..');\nread(join(top, 'server', 'gone'));";
  assert(named('clients/desktop/scripts/a.mjs', js).includes('server/gone'));
  const ps = "$client = Split-Path -LiteralPath $PSScriptRoot\nCopy (Join-Path $client '../shared/gone') $to";
  assert(named('clients/windows/Scripts/a.ps1', ps).includes('clients/shared/gone'));
  const sh = 'repo=$(cd "$(dirname "$0")/.." && pwd -P)\nclients="$repo/clients"\ncp "$clients/gone" "$work/other"';
  assert.deepEqual(named('scripts/a.sh', sh).sort(), ['clients', 'clients/gone']);
});

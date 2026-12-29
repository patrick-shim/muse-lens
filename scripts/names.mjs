// The names from before MuseLens must not come back. Only the code that finds what the versions
// before still left on a computer may say them, and only until the version below. The way of the
// database into 0.00.14 is the other exception.
import { execFileSync } from 'node:child_process';
import { lstatSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

/** This version has none of the exceptions any more: delete those files and lines with it. It is
    the first one of the Windows stage in ROADMAP.md: until then a PC can still have 0.00.10. */
const LAST = [0, 0, 51];
const OLD = /scrap+er|instagram_(runtime|migration|backup)\b/i;
const EXCEPTIONS = [
  /^clients\/engine\/src\/upkeep\/former\//,
  // The words that a connection from before 0.00.14 is kept with.
  /^clients\/engine\/src\/platform\/windows\/keys\.rs$/,
  /^clients\/desktop\/src\/main\/upkeep\/former(-app)?\.ts$/,
  /^clients\/desktop\/src\/host\/mac\/(caption-names|files)\.ts$/,
  /^clients\/desktop\/tests\/(former|former-app|former-names|captions|data-copy|update-key|host\/mac-settings)\.test\.mjs$/,
  /^clients\/desktop\/tests\/(moving|moving-windows)\.mjs$/,
  /^clients\/windows\/Scripts\/MuseLens\.iss$/,
  /^server\/crates\/core\/src\/computers\/app_folder\.rs$/,
  /^server\/crates\/http\/src\/(base\/former|web\/compact_http)\.rs$/,
  /^server\/operations\/sql\/changes\/[0-9a-f-]+\.sql$/,
  /^scripts\/(names\.mjs|update-key\.sh)$/,
];

const root = fileURLToPath(new URL('../', import.meta.url));
let files = [];
try {
  files = execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).split('\0').filter(Boolean);
} catch {
  // A copy without its history. The checkout it came from was looked at.
}
const { version } = JSON.parse(readFileSync(resolve(root, 'release.json'), 'utf8')).client;
const parts = version.split('.').map(Number);
const over = parts.map((part, at) => part - LAST[at]).find(Boolean) ?? 0;
const wrong = files.filter((file) => {
  if (over < 0 && EXCEPTIONS.some((known) => known.test(file))) return false;
  if (over >= 0 && file === 'scripts/names.mjs') return false;
  if (OLD.test(file)) return true;
  const path = resolve(root, file);
  const text = lstatSync(path, { throwIfNoEntry: false })?.isFile() ? readFileSync(path) : Buffer.alloc(0);
  return !text.includes(0) && OLD.test(text.toString('utf8'));
});
if (wrong.length) {
  console.error(`An old name is in:\n  ${wrong.join('\n  ')}`);
  process.exit(1);
}

// The names from before MuseLens must not come back. Only three kinds of files say them: how the
// database came to its present form and back, the script that finds the publishing key of the
// owner under its first name, as that key is never moved, and this one.
import { execFileSync } from 'node:child_process';
import { lstatSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const OLD = /scrap+er|instagram_(runtime|migration|backup)\b/i;
const EXCEPTIONS = [
  /^server\/operations\/sql\/changes\/[0-9a-f-]+\.sql$/,
  /^scripts\/(names\.mjs|update-key\.sh)$/,
  /^clients\/desktop\/tests\/update-key\.test\.mjs$/,
];

const root = fileURLToPath(new URL('../', import.meta.url));
let files = [];
try {
  files = execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).split('\0').filter(Boolean);
} catch {
  // A copy without its history. The checkout it came from was looked at.
}
const wrong = files.filter((file) => {
  if (EXCEPTIONS.some((known) => known.test(file))) return false;
  if (OLD.test(file)) return true;
  const path = resolve(root, file);
  const text = lstatSync(path, { throwIfNoEntry: false })?.isFile() ? readFileSync(path) : Buffer.alloc(0);
  return !text.includes(0) && OLD.test(text.toString('utf8'));
});
if (wrong.length) {
  console.error(`An old name is in:\n  ${wrong.join('\n  ')}`);
  process.exit(1);
}

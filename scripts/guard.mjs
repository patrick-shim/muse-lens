// Keeps keys, private addresses, names and pictures out of git. The hooks of .githooks ask it before
// a commit and before a push, so nothing leaves this computer first.
//   node scripts/guard.mjs                 looks at every file of this checkout
//   node scripts/guard.mjs on [LIST]       turns the hooks on in this checkout (tidy.mjs does it too)
//   node scripts/guard.mjs folder PATH     looks into an app, or an image that was unpacked
//   node scripts/guard.mjs staged | message FILE | push REMOTE URL     for the hooks
// What is private by itself, as names of people, computers and profiles, stands in a list outside of
// the repository: ~/.config/muselens/private-words.txt, or the LIST above. One regular expression a
// line, # begins a comment. Without that list nothing can be pushed to the public repository.
import { execFileSync } from 'node:child_process';
import { existsSync, lstatSync, readdirSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { CONVERSATION, leaks, WORDS } from './secrets.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
/** Whoever writes to the public repository has an address that names nobody. */
const NOBODY = /<(?:[^<>]*@users\.noreply\.github\.com|noreply@(?:github|anthropic)\.com)>/;

const git = (args, { at = root, input, encoding = 'utf8' } = {}) => execFileSync('git', ['-C', at, ...args], { input, encoding, maxBuffer: 1 << 30, stdio: ['pipe', 'pipe', 'pipe'] });
const maybe = (args, at) => { try { return git(args, { at }).trim(); } catch { return ''; } };

/** Turns the hooks on. A checkout with hooks of its own keeps them. */
export function turnOn(at) {
  if (process.env.CI || !existsSync(join(at, '.git')) || !existsSync(join(at, '.githooks')) || maybe(['config', 'core.hooksPath'], at)) return false;
  git(['config', 'core.hooksPath', '.githooks'], { at });
  return true;
}

/** The list outside of the repository, or null. In `programs` a word can be one of others, too:
 * the line "# in programs: EXPRESSION" says what stands there for the expression above it. */
export function privateList(at, { programs = false } = {}) {
  const file = maybe(['config', '--type=path', 'muselens.private'], at) || join(homedir(), '.config/muselens/private-words.txt');
  if (!existsSync(file)) return null;
  const lines = [];
  for (const line of readFileSync(file, 'utf8').split(/\r?\n/)) {
    const there = /^# in programs: (.+)$/.exec(line)?.[1];
    if (there && programs) lines.splice(-1, 1, there);
    else if (line.trim() && !line.startsWith('#')) lines.push(line);
  }
  return lines.map((line) => new RegExp(line, 'iu'));
}

const pictures = (at) => JSON.parse(readFileSync(join(at, 'scripts/pictures.json'), 'utf8'));
const isPublic = (at, url) => new RegExp(`[/:]${JSON.parse(readFileSync(join(at, 'release.json'), 'utf8')).repository}(?:\\.git)?/?$`, 'i').test(url);

/** Objects of git with what is in them. */
function* objects(at, names) {
  if (!names.length) return;
  const said = git(['cat-file', '--batch'], { at, input: Buffer.from(`${names.join('\n')}\n`), encoding: 'buffer' });
  for (let from = 0, i = 0; i < names.length; i += 1) {
    const end = said.indexOf(10, from);
    const [name, type, size] = said.subarray(from, end).toString().split(' ');
    yield { name, type, bytes: said.subarray(end + 1, end + 1 + Number(size)) };
    from = end + 2 + Number(size);
  }
}

/** What a commit or a tag says, with who wrote it. In a private repository only keys are looked for. */
export function said(name, words, { open, own }) {
  const wrong = [];
  for (const [expression, what] of WORDS) if (expression.test(words)) wrong.push(`${name} holds ${what}`);
  if (!open) return wrong;
  if (CONVERSATION.test(words)) wrong.push(`${name} links to a private conversation`);
  if (/^_?Requested by|claude-projects-attribution/m.test(words)) wrong.push(`${name} names who asked for it`);
  if (own.some((expression) => expression.test(words))) wrong.push(`${name} holds something of the private list`);
  for (const [, role, who] of words.split('\n\n')[0].matchAll(/^(author|committer|tagger) (.*)$/gm)) if (!NOBODY.test(who)) wrong.push(`${name} has the mail address of its ${role}: use the noreply address of GitHub`);
  return wrong;
}

export function staged(at) {
  const rows = git(['diff', '--cached', '--raw', '-z', '--no-abbrev', '--no-renames', '--diff-filter=ACMT'], { at }).split('\0');
  const files = [];
  for (let i = 0; i + 1 < rows.length; i += 2) if (!rows[i].split(' ')[1].startsWith('16')) files.push([rows[i].split(' ')[3], rows[i + 1]]);
  const look = { pictures: pictures(at), own: privateList(at) ?? [] };
  return [...objects(at, files.map(([name]) => name))].flatMap(({ bytes }, i) => leaks(files[i][1], bytes, look));
}

/** Everything that would leave: every file of every new commit, so also one that a later commit takes out. */
export function pushed(at, remote, url, lines) {
  const open = isPublic(at, url);
  const own = privateList(at);
  if (open && !own) return ['The list of private words is missing, and this repository is public: node scripts/guard.mjs on LIST'];
  const wrong = [];
  for (const line of lines.split('\n').filter(Boolean)) {
    const [, here, , there] = line.split(' ');
    if (/^0+$/.test(here)) continue;
    const known = !/^0+$/.test(there) && maybe(['cat-file', '-t', there], at) ? [there] : [];
    const list = git(['rev-list', '--objects', here, '--not', ...known, ...(remote === url ? [] : [`--remotes=${remote}`])], { at }).split('\n').filter(Boolean).map((row) => [row.slice(0, here.length), row.slice(here.length + 1)]);
    const look = { pictures: pictures(at), own: own ?? [] };
    let commits = 0;
    const found = [];
    for (const [i, { name, type, bytes }] of [...objects(at, list.map(([id]) => id))].entries()) {
      if (type === 'blob') found.push(...leaks(list[i][1], bytes, look));
      else if (type !== 'tree') { found.push(...said(`${type} ${name.slice(0, 8)}`, bytes.toString('utf8'), { open, own: look.own })); commits += 1; }
    }
    // One version is one commit there. More is the history of another repository.
    if (open && commits > 50) wrong.push(`${commits} commits at once: this is the history of another repository`);
    wrong.push(...found);
  }
  return [...new Set(wrong)];
}

function everything(at) {
  const look = { pictures: pictures(at), own: privateList(at) ?? [] };
  return git(['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { at }).split('\0').filter((name) => name && existsSync(join(at, name)) && lstatSync(join(at, name)).isFile()).flatMap((name) => leaks(name, readFileSync(join(at, name)), look));
}

/** An app or an image holds programs of others, with pictures, certificates and addresses of theirs. */
function folder(path, own) {
  const wrong = [];
  const walk = (at) => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const file = join(at, entry.name);
      if (entry.isDirectory()) walk(file);
      else if (entry.isFile()) {
        const name = relative(path, file);
        // What the system of an image brings: its keyrings, records, and libraries that know how a key begins.
        const others = /^(?:etc\/(?:ssl|apt)|usr\/(?:share|lib)|var\/(?:lib\/dpkg|log))\//.test(name);
        const library = /^usr\/lib\/.*\.so[.\d]*$/.test(name);
        const known = [/ is a picture/, /\.(asar|exe|app) may hold/, ...(others ? [/ may hold a secret/, / is a database/] : []), ...(library ? [/ holds (?:a private key|a sign-in of a browser)/] : [])];
        wrong.push(...leaks(name, readFileSync(file), { own, places: false }).filter((line) => !known.some((one) => one.test(line))));
      }
    }
  };
  walk(path);
  return wrong;
}

function main([what = 'all', ...rest]) {
  const usage = () => { console.error('guard.mjs [on [LIST] | folder PATH | staged | message FILE | push REMOTE URL]'); process.exit(2); };
  const count = { all: [0], on: [0, 1], folder: [1], staged: [0], message: [1], push: [2] }[what];
  if (!count?.includes(rest.length)) usage();
  if (what === 'on') {
    git(['config', 'core.hooksPath', '.githooks']);
    if (rest[0]) git(['config', 'muselens.private', resolve(rest[0])]);
    const own = privateList(root);
    console.log(own ? `The hooks are on, with ${own.length} private expressions` : 'The hooks are on. The list of private words is missing: see the top of scripts/guard.mjs');
    return;
  }
  let wrong;
  if (what === 'all') wrong = everything(root);
  else if (what === 'folder') { if (!existsSync(rest[0])) usage(); wrong = folder(resolve(rest[0]), privateList(root, { programs: true }) ?? []); }
  else if (what === 'staged') wrong = staged(root);
  else if (what === 'message') wrong = said('The message', `\n\n${readFileSync(rest[0], 'utf8').replace(/^#.*$/gm, '')}`, { open: isPublic(root, maybe(['remote', 'get-url', 'origin'], root)), own: privateList(root) ?? [] });
  else wrong = pushed(root, rest[0], rest[1], readFileSync(0, 'utf8'));
  if (!wrong.length) { if (what === 'all' || what === 'folder') console.log('Nothing private'); return; }
  console.error(wrong.join('\n'));
  console.error({ staged: 'Stopped: nothing was committed.', message: 'Stopped: nothing was committed.', push: 'Stopped: nothing was pushed. A later commit does not take it out: change the commit that has it.' }[what] ?? `${wrong.length} to look at`);
  process.exitCode = 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));

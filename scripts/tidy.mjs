// What nobody calls, files that grow too large, layers that reach upwards, scripts that go their own
// way, secrets, and addresses, folders and names of one installation that stand in the code.
//   node scripts/tidy.mjs
// tidy.json holds what may stay as it is, and why. An entry that is no longer needed has to go,
// and the lines of a large file only go down.
import { execFileSync } from 'node:child_process';
import { readFileSync, realpathSync } from 'node:fs';
import { basename, dirname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { looks as unlike } from './looks.mjs';
import { leaks } from './secrets.mjs';
import { turnOn } from './guard.mjs';

const TEXT = /\.(rs|sql|toml|ts|tsx|cts|mts|js|cjs|mjs|css|html|json|md|sh|ps1|ya?ml|service|timer|h|mm|cpp|cc|txt|py|plist|j2)$|(^|\/)(Dockerfile[^/]*|CMakeLists\.txt)$/;
const GENERATED = /(^|\/)(dist|generated)\/|package-lock\.json$|\.schema\.json$/;
const TEST = /(^|\/)([Tt]ests?|examples|fixtures|gallery)\/|(^|[/._])tests?\.\w+$|(^|\/)test_\w+\.rs$/;
// An address of a computer, one on the internet or of a database, a folder of one computer, the
// database, a port of this computer, a model that somebody else made, and a name in quotes that
// only a network knows. 0.0.16.0 is a version of Windows.
const FIXED =
  /(?<=127\.0\.0\.1|localhost):\d{4,5}\b|\b(?:qwen|gemma|llama|llava)[\d.]+[\w-]*:[\w.-]+|(?<![\w.])(?!0\.0\.(?!0\.0\b))(?:\d{1,3}\.){3}\d{1,3}(?![\w.])|\b[a-z][a-z+]*:\/\/(?:[\w.%-]+(?::[^@\s'"`/]*)?@)?(?!(?:[\w-]+)(?=["'`/\s]))[\w-]+\.[\w.-]+|\b(?:postgres(?:ql)?|mysql|redis|mongodb):\/\/[^\s"'`{$<]+|(?<![\w./-])\/(?:mnt|home|Users|Volumes|srv)\/\w[\w./-]*|[A-Z]:(?:\\{1,2}|\/)Users(?:\\{1,2}|\/)\w+|\bmuselens_db\b|(?<=["'`@]\.?)(?:[\w-]+\.)+(?:com|net|org|kr|io|dev|me|local|lan|internal|home)(?=["'`:/])/g;
const CODE = /\.(rs|ts|tsx|cts|js|mjs|css|sh|mm)$/;

const UNDER_TEST = /#\[cfg\([^\]]*\btest\b[^\]]*\)\]\s*(?:#\[[^\]]*\]\s*)*$/;

const HANGUL = /[가-힣]/;
/** What a person reads stands in English in the code and has its Korean in a catalog. */
function unspoken(plain, files, { in: folders, but }) {
  const wrong = but.filter(({ file }) => !HANGUL.test(plain.get(file) ?? '')).map(({ file }) => `${file} has no Korean any more: take it out of "translated"`);
  const done = [...plain].filter(([file]) => CODE.test(file) && folders.some((folder) => file.startsWith(folder)) && !but.some((one) => one.file === file));
  for (const [file, text] of done)
    for (const line of text.split('\n'))
      if (HANGUL.test(line.replace(/^\s*(?:\/\/[^/!]|\*).*|\s\/\/ .*/, '').replace(/'[가-힣]'/g, ''))) wrong.push(`${file} says in Korean what belongs into a catalog: ${line.trim().slice(0, 60)}`);
  const catalogs = [...files].filter(([file]) => /^server\/crates\/language\/ko\/\w+\.json$/.test(file)).map(([file, text]) => [file, Object.keys(JSON.parse(text))]);
  if (!catalogs.length) return wrong;
  const known = new Set(catalogs.flatMap(([, phrases]) => phrases));
  // As the compiler reads them: a text goes on after a backslash, and an explanation over lines.
  const plainly = (text) => text.replace(/\\\n\s*/g, '').replace(/\n\s*\/\/\/ (?=\S)/g, ' ').replace(/\\n/g, '\n').replace(/\\(["\\])/g, '$1');
  const rust = [...plain].filter(([file]) => file.endsWith('.rs'));
  for (const [file, text] of rust)
    for (const [, phrase] of text.matchAll(/\bsay!\(\s*"((?:[^"\\]|\\[^])*)"/g))
      if (!file.startsWith('server/crates/language/') && !known.has(plainly(phrase))) wrong.push(`${file} says what no catalog has: ${plainly(phrase).slice(0, 60)}`);
  // An explanation of a command is said by its help.
  const said = rust.map(([file]) => plainly(files.get(file))).join('\n');
  for (const [file, phrases] of catalogs)
    for (const phrase of phrases) if (!said.includes(phrase)) wrong.push(`${file} has what nothing says: ${phrase.slice(0, 60)}`);
  return wrong;
}

/** Everything that is wrong in a repository, one line each. */
export function untidy(root, { idle, large, lines, layers, fixed, looks, tied = {}, order = {}, translated = { in: [], but: [] } }) {
  const names = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 26 }).split('\0');
  const files = new Map(
    names
      .filter((file) => TEXT.test(file) && !GENERATED.test(file))
      .flatMap((file) => {
        try {
          return [[file, readFileSync(join(root, file), 'utf8')]];
        } catch (error) {
          if (error.code === 'ENOENT') return []; // Deleted, and not yet committed.
          throw error;
        }
      }),
  );
  const read = (file) => { try { return readFileSync(join(root, file)); } catch (error) { if (/ENOENT|EISDIR/.test(error.code)) return null; throw error; } };
  const pictures = JSON.parse(read('scripts/pictures.json') ?? '{}');
  const wrong = names.filter(Boolean).flatMap((name) => { const bytes = read(name); return bytes ? leaks(name, bytes, { pictures }) : []; });
  const found = new Set();
  const unused = (name, what) => {
    const known = [name, name.split(' ')[0]].find((one) => idle[one]);
    found.add(known);
    if (!known) wrong.push(`${name} ${what}`);
  };

  // ---- What nobody calls ----
  const plain = new Map();
  for (const [file, text] of files) if (!TEST.test(file)) plain.set(file, withoutTests(file, text));
  const words = new Map();
  for (const [file, text] of plain)
    if (!/\.(md|json)$/.test(file)) for (const [word] of text.matchAll(/[A-Za-z_]\w*/g)) words.set(word, (words.get(word) ?? 0) + 1);
  // What a type can do is no use of it.
  for (const [file, text] of plain)
    if (file.endsWith('.rs')) for (const [, word] of text.matchAll(/^\s*impl(?:<[^>\n]*>)? (?:[^{\n]* for )?(\w+)/gm)) words.set(word, words.get(word) - 1);
  for (const [file, text] of plain) {
    const items = file.endsWith('.rs')
      ? /^\s*pub(?:\([^)]*\))? (?:async |const |unsafe )*(?:fn|struct|enum|union|const|trait|type|static) (\w+)/gm
      : /\.(ts|tsx|cts)$/.test(file)
        ? /^export (?:default )?(?:async )?(?:abstract )?(?:const|let|function\*?|class|type|interface|enum) (\w+)/gm
        : null;
    if (items) for (const { 1: name, index: at } of text.matchAll(items)) if (words.get(name) === 1 && !UNDER_TEST.test(text.slice(0, at))) unused(`${file} ${name}`, 'is called by nothing but tests');
  }
  const everything = [...files.values()].join('\n');
  for (const file of files.keys())
    if (/\.sql$/.test(file) && !/\/sql\/changes\//.test(file) && !everything.includes(basename(file))) unused(file, 'is read by nothing');
  const styles = [...plain].filter(([file]) => /\.(ts|tsx|html|js|mjs|rs)$/.test(file)).map(([, text]) => text).join('\n');
  for (const [file, text] of plain)
    if (file.endsWith('.css'))
      for (const name of new Set([...text.replace(/\/\*[^]*?\*\/|url\([^)]*\)|"[^"]*"/g, '').matchAll(/\.([a-z][\w-]*)(?=[^;{}]*\{)/g)].map(([, name]) => name)))
        // A part of the name can be a value: tone-${tone}.
        if (!new RegExp(`(?<![\\w-])${name}(?![\\w-])`).test(styles) && !name.split('-').some((_, at, parts) => at && styles.includes(`${parts.slice(0, at).join('-')}-\${`)))
          unused(`${file} .${name}`, 'is on no element');
  for (const [file, text] of files) {
    const folder = dirname(file) === '.' ? '' : `${dirname(file)}/`;
    const inside = (own) => [...files].filter(([other]) => own.some((start) => other.startsWith(folder + start)));
    if (basename(file) === 'Cargo.toml') {
      const code = inside(['src/', 'tests/', 'examples/', 'build.rs']).map(([, source]) => source).join('\n');
      const wanted = /^\[(?:target\..*\.)?(?:dev-|build-)?dependencies\]\n((?:(?!\[).*\n?)*)/gm;
      for (const [, part] of text.matchAll(wanted))
        for (const [, name] of part.matchAll(/^([\w-]+)(?=\s*[.=])/gm))
          if (code && !new RegExp(`\\b${name.replaceAll('-', '_')}\\b`).test(code) && !new RegExp(`"(?:dep:)?${name}[/"]`).test(text)) unused(`${file} ${name}`, 'is a dependency without a use');
    }
    const [, shared = ''] = /^\[workspace\.dependencies\]\n((?:(?!\[).*\n?)*)/m.exec(basename(file) === 'Cargo.toml' ? text : '') ?? [];
    const members = inside(['']).filter(([other]) => other !== file && other.endsWith('Cargo.toml')).map(([, source]) => source).join('\n');
    for (const [, name] of shared.matchAll(/^([\w-]+)(?=\s*[.=])/gm)) if (!new RegExp(`^${name}\\s*[.=]`, 'm').test(members)) unused(`${file} ${name}`, 'is a dependency without a use');
    if (basename(file) === 'package.json') {
      const { dependencies, devDependencies } = JSON.parse(text);
      // Styles are shared, so a font can be used by a file of another folder.
      const code = [...inside(['']), ...[...files].filter(([other]) => other.endsWith('.css'))].filter(([other]) => CODE.test(other)).map(([, source]) => source).join('\n');
      for (const name of Object.keys({ ...dependencies, ...devDependencies }))
        if (!name.startsWith('@types/') && !code.includes(`${name}`) && !new RegExp(`"[^"]*\\b${name === 'typescript' ? 'tsc' : name}\\b[^"]*"`).test(JSON.stringify(JSON.parse(text).scripts ?? {})))
          unused(`${file} ${name}`, 'is a dependency without a use');
    }
  }
  for (const name of Object.keys(idle)) if (!found.has(name)) wrong.push(`${name} is used or gone: take it out of "idle"`);

  // ---- Values of one installation ----
  const used = new Set();
  for (const [file, text] of plain) {
    if (/(^|\/)tidy\.json$|\.(md|txt)$|\.(LICENSE|NOTICES?)$/.test(file)) continue;
    for (const [value] of text.replace(/^\s*#(?![![]).*$/gm, '').matchAll(FIXED)) {
      const known = fixed.find((one) => new RegExp(`^(?:${one.value})$`).test(value) && (!one.in || one.in.some((start) => file.startsWith(start))));
      if (known) used.add(known);
      else wrong.push(`${file} holds ${value}: read it from the settings`);
    }
  }
  wrong.push(...unspoken(plain, files, translated));
  for (const one of fixed) if (!used.has(one)) wrong.push(`"${one.value}" is in no code any more: take it out of "fixed"`);

  // ---- Scripts that a person starts, by COMMANDS.md ----
  for (const [file, text] of files) {
    if (!file.endsWith('.sh') || !text.startsWith('#!') || /(^|\/)lib\//.test(file)) continue;
    const say = (what) => wrong.push(`${file} ${what}`);
    if (!/^#!.*\n# \S/.test(text)) say('does not say in its second line what it does');
    if (!/^set -\w*uo pipefail$/m.test(text)) say('goes on after a mistake: set -euo pipefail');
    const other = new Set([...text.matchAll(/\bexit (\d+)/g)].map(([, code]) => code).filter((code) => code > 2));
    if (other.size) say(`ends with ${[...other].join(', ')}: 0 is done, 1 failed, 2 wrong use or something missing`);
    if (/\$\{\d+:\?\s*usage/i.test(text)) say('ends a wrong use with 1: print the use and exit 2');
  }

  // ---- Files that grow too large ----
  for (const [file, text] of files) {
    if (!CODE.test(file)) continue;
    const count = text.split('\n').length - 1;
    const most = large[file] ?? (TEST.test(file) ? lines.test : lines.code);
    if (count > most) wrong.push(`${file} has ${count} lines, more than ${most}: move a part with a meaning of its own out of it`);
    else if (large[file] && (count <= (TEST.test(file) ? lines.test : lines.code) || count < most - lines.slack)) wrong.push(`${file} has only ${count} lines now: lower or remove its ${most} in "large"`);
  }
  for (const file of Object.keys(large)) if (!files.has(file)) wrong.push(`${file} is gone: take it out of "large"`);

  // ---- Layers ----
  for (const { of, may } of layers) {
    const allowed = [of, ...may];
    for (const [file, text] of files) {
      if (!file.startsWith(of)) continue;
      const reaches = file.endsWith('Cargo.toml')
        ? [...text.matchAll(/^muselens-([\w-]+)(?=\s*[.=])/gm)].map(([, name]) => `server/crates/${name}/`)
        : /\.(ts|tsx|cts)$/.test(file) && !TEST.test(file)
          ? imported(file, text)
          : [];
      for (const target of reaches) if (!allowed.some((start) => target.startsWith(start) || `${target}/` === start)) wrong.push(`${file} reaches ${target}, which its layer may not`);
    }
  }

  // ---- Parts that need each other ----
  // Two parts that call each other are one part in two places: nobody can read, test or replace
  // one of them alone. A part is a file or folder directly in `src/` of a crate.
  const loose = new Set();
  for (const crate of new Set([...files.keys()].flatMap((file) => /^(.*\/src)\/lib\.rs$/.exec(file)?.[1] ?? []))) {
    for (const knot of knots(crate, plain)) {
      const known = Object.keys(tied).find((one) => one === `${crate}: ${knot.join(' ')}`);
      if (known) loose.add(known);
      else wrong.push(`${crate}: ${knot.join(', ')} need each other: move what both need below them`);
    }
  }
  for (const one of Object.keys(tied)) if (!loose.has(one)) wrong.push(`"${one}" is no knot any more: take it out of "tied"`);

  // The parts of one crate or of a folder of the app, from the ground up: each may call only those before it.
  for (const [crate, parts] of Object.entries(order)) {
    for (const [file, text] of files) if (file.startsWith(`${crate}/`) && /\.(ts|tsx|cts)$/.test(file) && !TEST.test(file)) wrong.push(...upwards(file, text, `${crate}/`, parts));
    for (const [name, called] of callsWithin(crate, plain)) {
      const at = parts.indexOf(name);
      if (at < 0) wrong.push(`${crate}/${name} has no place in the "order" of its crate`);
      else for (const other of called) if (parts.indexOf(other) > at) wrong.push(`${crate}/${name} calls ${other}, which stands above it`);
    }
  }

  // One table or one line of the document of the structure names all the parts of a folder.
  const told = files.get('STRUCTURE.md')?.split(/\n(?=#)/).flatMap((section) => [section, ...section.split('\n')]);
  for (const [of, parts] of told ? Object.entries(order) : []) {
    const missing = told.map((text) => parts.filter((part) => !text.includes(`\`${part}\``))).reduce((least, next) => (next.length < least.length ? next : least));
    if (missing.length) wrong.push(`STRUCTURE.md does not say in one place what is in ${of}: ${missing.join(', ')}`);
  }

  // ---- Looks ----
  if (looks) wrong.push(...unlike(files, looks));
  return wrong;
}

const imported = (file, text) => [...text.matchAll(/(?:from|import\(|import)\s*'(\.[^']+)'/g)].map(([, path]) => normalize(join(dirname(file), path)));

/** What a file uses of the parts above its own. Files beside the parts put them together and may use all. */
function upwards(file, text, of, parts) {
  const partOf = (path) => (path.startsWith(of) ? path.slice(of.length).split('/') : undefined);
  const [mine, ...inside] = partOf(file);
  if (!inside.length) return [];
  if (!parts.includes(mine)) return [`${file} has no place in the "order" of ${of}`];
  return imported(file, text)
    .filter((path) => {
      const [part, ...rest] = partOf(path) ?? [mine];
      return part !== mine && !(rest.length && parts.indexOf(part) >= 0 && parts.indexOf(part) < parts.indexOf(mine));
    })
    .map((path) => `${file} reaches ${path}, which stands above ${mine}`);
}

/** Which parts of a crate each of its parts calls. */
function callsWithin(crate, plain) {
  const part = (file) => file.slice(crate.length + 1).split('/')[0].replace(/\.rs$/, '');
  const calls = new Map();
  for (const file of plain.keys()) if (file.startsWith(`${crate}/`) && file.endsWith('.rs') && !['lib', 'main', 'bin'].includes(part(file))) calls.set(part(file), new Set());
  for (const [file, text] of plain) {
    const mine = file.startsWith(`${crate}/`) && file.endsWith('.rs') && !/tests?\.rs$|_tests\//.test(file) && calls.get(part(file));
    if (!mine) continue;
    // As many `super` as the file lies deep lead to the crate, too.
    const deep = file.slice(crate.length + 1).replace(/(?:\/mod)?\.rs$/, '').split('/').length;
    const top = `(?:\\bcrate|(?<!super::)\\bsuper(?:::super){${deep - 1}})::`;
    const named = [...text.matchAll(new RegExp(`${top}(\\w+)`, 'g'))].map(([, name]) => name);
    for (let [, list] of text.matchAll(new RegExp(`${top}\\{([^;]*)\\};`, 'g'))) {
      for (let before; before !== list; ) [before, list] = [list, list.replace(/\{[^{}]*\}/g, '')];
      named.push(...[...list.matchAll(/(?:^|,)\s*(\w+)/g)].map(([, name]) => name));
    }
    for (const name of named) if (calls.has(name) && name !== part(file)) mine.add(name);
  }
  return calls;
}

/** The parts of a crate that lead back to themselves, each group in one list. */
function knots(crate, plain) {
  const calls = callsWithin(crate, plain);
  const reach = (from) => {
    const seen = new Set();
    for (const next = [from]; next.length; ) for (const name of calls.get(next.pop())) if (!seen.has(name)) next.push(name), seen.add(name);
    return seen;
  };
  const reached = new Map([...calls.keys()].map((name) => [name, reach(name)]));
  const groups = [...reached].filter(([name, seen]) => seen.has(name)).map(([name, seen]) => [...seen].filter((other) => reached.get(other).has(name)).sort());
  return [...new Map(groups.map((group) => [group.join(' '), group])).values()];
}

const TEST_MODULE = /#\[cfg\((?:all\()?test[^\]]*\)\]\s*(?:pub(?:\([^)]*\))? )?mod \w+ \{\n/;

/** The code without its comments and the tests in it. A module of tests ends with its indentation. */
export function withoutTests(file, text) {
  if (file.endsWith('.rs')) {
    for (let at; (at = TEST_MODULE.exec(text)); ) {
      const indent = text.slice(text.lastIndexOf('\n', at.index) + 1, at.index);
      const end = text.indexOf(`\n${indent}}`, at.index);
      text = text.slice(0, at.index) + (end < 0 ? '' : text.slice(end + indent.length + 2));
    }
  }
  if (file.endsWith('.rs') || /\.(ts|tsx|cts|mjs|js)$/.test(file)) return text.replace(/^\s*(?:\/\/|\/?\*)[^\n]*|(?<=[\s;,{}])\/\/ [^\n"'`]*$/gm, '');
  return text;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  if (turnOn(root)) console.log('Turned on the hooks that keep secrets out of git: see scripts/guard.mjs');
  const wrong = untidy(root, JSON.parse(readFileSync(join(root, 'scripts/tidy.json'), 'utf8')));
  for (const line of wrong) console.error(line);
  console.log(wrong.length ? `${wrong.length} to tidy up` : 'Tidy');
  process.exit(wrong.length ? 1 : 0);
}

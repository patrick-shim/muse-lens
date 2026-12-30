// Which module of the Rust crates uses which, read from the paths in the code. A module here is a file
// or folder directly in `src/` (a part) or directly in such a folder. Rather too many than too few are
// named: a part that is named alone counts with all that lies in it.

import { withoutTests } from './tidy.mjs';

export const TESTS = /(?:^|\/)(?:tests?|\w+_tests?)(?:\.rs$|\/)/;

/** The paths that begin at a place of the text: `a::{b::c, d}` is `a b c` and `a d`. */
function pathsAt(text, at) {
  const found = [];
  const eat = (pattern, from) => pattern.exec(text.slice(from, from + 200))[0].length;
  const read = (from, before) => {
    const path = [...before];
    for (let here = from; ; ) {
      here += eat(/^\s*/, here);
      if (text[here] === '{') {
        do {
          here = read(here + 1, path);
          here += eat(/^\s*/, here);
        } while (text[here] === ',');
        return here + 1;
      }
      const word = /^(?:\w+|\*)?/.exec(text.slice(here, here + 200))[0];
      if (word) path.push(word);
      here += word.length;
      const next = word ? eat(/^(?:\s*::(?!\s*<)\s*)?/, here) : 0;
      if (next) { here += next; continue; }
      if (path.length > before.length) found.push(path);
      return here + eat(/^(?:\s+as\s+\w+)?/, here);
    }
  };
  read(at, []);
  return found;
}

/** The module that a file belongs to. A program without a library beside it is the crate itself. */
export function moduleOf(crates, file, files) {
  const crate = Object.keys(crates).find((name) => file.startsWith(`${crates[name]}/`));
  if (!crate) return undefined;
  const way = file.slice(crates[crate].length + 1).replace(/\.\w+$/, '').split('/').filter((name) => name !== 'mod');
  const root = way[0] === 'lib' || (way[0] === 'main' && !files.has(`${crates[crate]}/lib.rs`));
  return root ? crate : [crate, ...way.slice(0, 2)].join('/');
}

/**
 * The modules of the crates and what each uses. `crates` gives every crate its folder, `files` the text
 * of every file. A module is named `crate`, `crate/part` or `crate/part/module`.
 */
export function modules(crates, files) {
  const all = new Map();
  for (const [file, text] of files) {
    const name = moduleOf(crates, file, files);
    if (!name) continue;
    if (!all.has(name)) all.set(name, { files: [], uses: new Set(), tests: new Set() });
    if (file.endsWith('.rs')) all.get(name).files.push([file, text]);
  }
  const within = (name) => [...all.keys()].filter((one) => one === name || one.startsWith(`${name}/`));
  /** The modules that a path of a crate leads to. */
  const reached = (crate, [part, module]) => {
    const whole = `${crate}/${part}`;
    if (!within(whole).length) return [crate].filter((one) => all.has(one));
    if (module === undefined) return within(whole);
    return [whole, `${whole}/${module}`].filter((one) => all.has(one));
  };
  // Functions that a module adds to a type of another one: who calls them does not name that module.
  const added = new Map(), homes = new Map();
  for (const [name, { files: mine }] of all) for (const [file, text] of mine) {
    if (TESTS.test(file)) continue;
    const own = new Set([...text.matchAll(/^\s*(?:pub(?:\([^)]*\))? )?(?:struct|enum|trait) (\w+)/gm)].map(([, type]) => type));
    const crate = name.split('/')[0];
    for (const type of own) homes.set(`${crate}/${type}`, (homes.get(`${crate}/${type}`) ?? new Set()).add(name));
    // What it does for a trait has no `pub`, and is called the same way.
    for (const [, trait, type, body] of text.matchAll(/^impl(?:<[^{]*?>)? (?:([\w:]+)(?:<[^{]*?>)? for )?(\w+)[^{\n]*\{\n([^]*?)^\}/gm)) if (!own.has(type))
      for (const [, one] of body.matchAll(trait ? /^ {4}(?:async )?fn (\w+)/gm : /^ {4}pub(?:\([^)]*\))? (?:async )?fn (\w+)/gm)) added.set(one, [...(added.get(one) ?? []), { by: name, type: `${crate}/${type}` }]);
  }
  // Modules that only exist in a test, though their name does not say so.
  const trial = (text, child) => new RegExp(`#\\[cfg\\([^\\]]*\\btest\\b[^\\]]*\\)\\]\\s*(?:pub(?:\\([^)]*\\))? )?mod ${child};`).test(text);

  const called = [];
  for (const [name, { files: mine, uses, tests }] of all) {
    const [crate, part, module] = name.split('/');
    const read = (file, text, add) => {
      const heads = new Map([['crate', crate], ...Object.keys(crates).map((one) => [`muselens_${one}`, one])]);
      for (const [, one, other] of text.matchAll(/\bmuselens_(\w+)(?:::\{\s*self)? as (\w+)/g)) if (one in crates) heads.set(other, one);
      for (const { 0: { length }, 1: head, index } of text.matchAll(/\b(\w+)\s*::\s*(?=[\w{*])/g))
        if (heads.has(head)) for (const path of pathsAt(text, index + length)) for (const one of reached(heads.get(head), path)) add.add(one);
      for (const { 0: way, index } of text.matchAll(/\b(?:super\s*::\s*)+/g))
        for (const [word, next] of pathsAt(text, index + way.length)) {
          // Without counting how high it goes: what lies beside it, and what lies beside its part.
          for (const one of [`${crate}/${part}`, `${crate}/${part}/${word}`, ...(way.length > 'super::'.length || !module ? [crate] : [])]) if (all.has(one)) add.add(one);
          if (all.has(`${crate}/${word}`) || within(`${crate}/${word}`).length) for (const one of reached(crate, [word, next ?? '*'])) add.add(one);
        }
      // What lies below it: by its name, and what nobody else can reach.
      for (const below of all.keys()) {
        const child = below.startsWith(`${name}/`) && below.slice(name.length + 1);
        if (child && !child.includes('/') && !(add === uses && trial(text, child)) && new RegExp(`\\b${child}::${part ? `|^\\s*mod ${child};` : ''}`, 'm').test(text)) add.add(below);
      }
      for (const [, one] of text.matchAll(/#\[path = "(\w+)\.rs"\]/g)) if (all.has(`${crate}/${one}`)) add.add(`${crate}/${one}`);
      for (const [, one] of text.matchAll(/\.(\w+)\(/g)) for (const other of added.get(one) ?? []) called.push([name, add, other]);
    };
    for (const [file, text] of mine) {
      read(file, text, tests);
      if (!TESTS.test(file.slice(crates[crate].length))) read(file, withoutTests(file, text), uses);
    }
  }
  // Only who knows the type can call them.
  const knows = new Map([...all.keys()].map((name) => [name, closure(all, [name])]));
  for (const [name, add, { by, type }] of called) if ([...knows.get(name)].some((one) => homes.get(type)?.has(one))) add.add(by);
  return all;
}

/** These modules, what their own tests use, and everything that all of those use. */
export function closure(all, names, tests = true) {
  const found = new Set();
  const add = (name) => {
    if (found.has(name) || !all.has(name)) return;
    found.add(name);
    all.get(name).uses.forEach(add);
  };
  for (const name of names) {
    add(name);
    if (tests) all.get(name)?.tests.forEach(add);
  }
  return found;
}

// What `tidy.mjs` finds, in a small repository of its own, and that this one is tidy.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { untidy } from './tidy.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const nothing = { idle: {}, large: {}, lines: { code: 10, test: 20, slack: 2 }, layers: [], fixed: [] };

function found(t, files, allowed = {}) {
  const folder = mkdtempSync(join(tmpdir(), 'tidy-'));
  t.after(() => rmSync(folder, { recursive: true }));
  execFileSync('git', ['init', '-q'], { cwd: folder });
  for (const [file, text] of Object.entries(files)) {
    mkdirSync(join(folder, dirname(file)), { recursive: true });
    writeFileSync(join(folder, file), text);
  }
  return untidy(folder, { ...nothing, ...allowed });
}

test('this repository is tidy', () => {
  assert.deepEqual(untidy(root, JSON.parse(readFileSync(join(root, 'scripts/tidy.json'), 'utf8'))), []);
});

test('a secret does not get in, by its name or as a key in a text', (t) => {
  const key = `-----BEGIN PRIVATE ${'KEY'}-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n`;
  const files = { '.env': 'A=1\n', 'server/env.example': 'A=\n', '.env.example': 'A=\n', 'settings/operator.env': 'A=1\n', 'a/x-server_0.00.25_2026-12-29_01234567_secrets.zip': 'PK', 'a/postgres_schema_dsn': 'x', 'notes.md': key, 'plain.md': 'Not the PRIVATE KEY.\n' };
  assert.deepEqual(found(t, files).sort(), [
    '.env may hold a secret: it must not be in the repository',
    'a/postgres_schema_dsn may hold a secret: it must not be in the repository',
    'a/x-server_0.00.25_2026-12-29_01234567_secrets.zip may hold a secret: it must not be in the repository',
    'notes.md:1 holds a private key: take it out, and make a new one if it was real',
    'settings/operator.env may hold a secret: it must not be in the repository',
  ]);
});

test('scripts say what they do and end as COMMANDS.md says', (t) => {
  const good = '#!/bin/bash\n# Does it.\nset -euo pipefail\n[[ $# == 1 ]] || exit 2\n';
  const bad = '#!/bin/bash\nname=${1:?usage: bad.sh NAME}\nexit 64\n';
  assert.deepEqual(found(t, { 'good.sh': good, 'read.sh': 'exit 9\n', 'bad.sh': bad }), [
    'bad.sh does not say in its second line what it does',
    'bad.sh goes on after a mistake: set -euo pipefail',
    'bad.sh ends with 64: 0 is done, 1 failed, 2 wrong use or something missing',
    'bad.sh ends a wrong use with 1: print the use and exit 2',
  ]);
});

test('what only tests call is found, and a help for tests is not', (t) => {
  const files = {
    'a/src/lib.rs': 'pub fn used() {}\npub fn alone() {}\n#[cfg(test)]\npub fn help() {}\n// alone\n#[cfg(test)]\nmod tests {\n fn a() { alone(); help(); }\n}\n',
    'a/src/main.rs': 'fn main() { used(); }\n',
    'b.ts': 'export const one = 1;\nexport function two() { return one; }\n',
    'b.test.ts': "import { two } from './b';\n",
  };
  assert.deepEqual(found(t, files), ['a/src/lib.rs alone is called by nothing but tests', 'b.ts two is called by nothing but tests']);
  const idle = { 'a/src/lib.rs': 'soon', 'b.ts two': 'soon' };
  assert.deepEqual(found(t, files, { idle }), []);
  assert.deepEqual(found(t, { ...files, 'c.ts': 'two();\n' }, { idle }), ['b.ts two is used or gone: take it out of "idle"']);
});

test('code after a module of tests counts, and what a type can do is no use of it', (t) => {
  const files = {
    'src/lib.rs': 'pub fn used() {}\npub struct Left;\nimpl Left {}\nimpl Drop for Left {}\n#[cfg(test)]\nmod tests {\n    fn a() {\n    }\n}\nfn b() { used(); }\n',
    'Cargo.toml': '[workspace.dependencies]\nserde = "1"\nsyn = "1"\n',
    'a/Cargo.toml': '[dependencies]\nserde.workspace = true\n',
  };
  assert.deepEqual(found(t, files), ['src/lib.rs Left is called by nothing but tests', 'Cargo.toml syn is a dependency without a use']);
});

test('statements, styles and libraries without a use', (t) => {
  const files = {
    'sql/read.sql': 'SELECT 1;\n',
    'sql/left.sql': 'SELECT 2;\n',
    'src/lib.rs': '#[path = "read.sql"]\nuse serde::X;\n',
    'Cargo.toml': '[dependencies]\nserde = "1"\nproc-macro2 = "1"\n',
    'a.css': '.on { color: red }\n.off { color: red }\n.tone-ok { color: red }\n',
    'a.tsx': '<p className={`on tone-${tone}`} />\n',
    'package.json': '{ "dependencies": { "react": "1", "left": "1" }, "devDependencies": { "typescript": "1" }, "scripts": { "check": "tsc" } }\n',
    'b.ts': "import 'react';\n",
  };
  assert.deepEqual(found(t, files), [
    'sql/left.sql is read by nothing',
    'a.css .off is on no element',
    'Cargo.toml proc-macro2 is a dependency without a use',
    'package.json left is a dependency without a use',
  ]);
});

test('a file may not grow, and its ceiling comes down with it', (t) => {
  const lines = (count) => 'x();\n'.repeat(count);
  assert.deepEqual(found(t, { 'a.mjs': lines(10), 'a.test.mjs': lines(20) }), []);
  assert.match(found(t, { 'a.mjs': lines(11) })[0], /^a\.mjs has 11 lines, more than 10/);
  assert.deepEqual(found(t, { 'a.mjs': lines(14) }, { large: { 'a.mjs': 15 } }), []);
  assert.match(found(t, { 'a.mjs': lines(16) }, { large: { 'a.mjs': 15 } })[0], /more than 15/);
  assert.match(found(t, { 'a.mjs': lines(12) }, { large: { 'a.mjs': 15 } })[0], /lower or remove its 15/);
  assert.match(found(t, {}, { large: { 'a.mjs': 15 } })[0], /is gone/);
});

test('a layer reaches only what it may', (t) => {
  const layers = [
    { of: 'server/crates/core/', may: [] },
    { of: 'app/main/', may: ['app/shared/'] },
  ];
  const files = {
    'server/crates/core/Cargo.toml': '[dependencies]\nmuselens-postgres.workspace = true\n',
    'server/crates/core/src/lib.rs': 'use muselens_postgres::X;\n',
    'app/main/a.ts': "import '../shared/a';\nimport './b';\nimport '../renderer/c';\n",
  };
  assert.deepEqual(found(t, files, { layers }), [
    'server/crates/core/Cargo.toml reaches server/crates/postgres/, which its layer may not',
    'app/main/a.ts reaches app/renderer/c, which its layer may not',
  ]);
});

test('a part of a folder uses only the parts below it, and the files beside the parts use all', (t) => {
  const files = {
    'app/main/start.ts': "import './high/a';\n",
    'app/main/low/a.ts': "import './b';\nimport type { X } from '../high/a';\nimport '../start';\n",
    'app/main/high/a.ts': "import '../low/a';\nimport '../../shared/a';\n",
    'app/main/new/a.ts': 'const a = 1;\n',
  };
  assert.deepEqual(found(t, files, { order: { 'app/main': ['low', 'high'] } }).sort(), [
    'app/main/low/a.ts reaches app/main/high/a, which stands above low',
    'app/main/low/a.ts reaches app/main/start, which stands above low',
    'app/main/new/a.ts has no place in the "order" of app/main/',
  ]);
});

test('parts of a crate that need each other are named, and an old knot leaves the list', (t) => {
  const files = {
    'a/src/lib.rs': 'mod low;\nmod one;\nmod two;\n',
    'a/src/low.rs': '// See [`crate::one`].\n#[cfg(test)]\nmod tests {\n    use crate::one::Y;\n}\n',
    'a/src/one.rs': 'use crate::{\n    low::{self, X},\n    two::Z,\n};\n',
    'a/src/two/deep.rs': 'fn z() { super::super::one::y(); crate::low::x() }\n',
  };
  assert.deepEqual(found(t, files), ['a/src: one, two need each other: move what both need below them']);
  assert.deepEqual(found(t, files, { tied: { 'a/src: one two': '' } }), []);
  assert.deepEqual(found(t, files, { tied: { 'a/src: one two': '', 'b/src: x y': '' } }), ['"b/src: x y" is no knot any more: take it out of "tied"']);
});

test('a part of a crate calls only those below it, and each has a place', (t) => {
  const files = { 'a/src/lib.rs': '', 'a/src/low/mod.rs': 'use crate::high::X;\n', 'a/src/high/mod.rs': '', 'a/src/new.rs': 'use crate::low::Y;\n' };
  assert.deepEqual(found(t, files, { order: { 'a/src': ['low', 'high'] } }), ['a/src/low calls high, which stands above it', 'a/src/new has no place in the "order" of its crate']);
});

test('the document of the structure names every part of a folder in one place', (t) => {
  const files = { 'a/src/lib.rs': '', 'a/src/low.rs': '', 'a/src/high.rs': '', 'STRUCTURE.md': '## a\n\n| `low` | |\n\n## b\n\n| `high` | |\n' };
  const allowed = { order: { 'a/src': ['low', 'high'] } };
  assert.deepEqual(found(t, files, allowed), ['STRUCTURE.md does not say in one place what is in a/src: high']);
  assert.deepEqual(found(t, { ...files, 'STRUCTURE.md': '## a\n\n| `low` | |\n| `high` | |\n' }, allowed), []);
});

test('an address, a folder or a name of one installation does not stay in the code', (t) => {
  const files = {
    'a.rs': '// http://10.0.0.1 in a comment\nlet a = "http://10.1.2.3:8081"; let b = "/mnt/photos"; let c = "1.2.3";\n',
    'b.sh': '# 10.0.0.2\nssh 10.0.0.3\n',
    'a.test.ts': "ask('http://10.0.0.4');\n",
    'c.ts': "const at = 'photos.example.kr'; // http://10.0.0.5\n",
    'd.rs': 'let a = self.net; let b = "0.0.16.0"; let c = "http://localhost/";\n',
    'e.rs': 'let a = "postgres://bob:pw@db/x"; let b = "nas.local"; let c = "C:\\\\Users\\\\bob"; let d = "0.0.0.0";\n',
  };
  const said = (value) => `${value}: read it from the settings`;
  assert.deepEqual(found(t, files), [said('a.rs holds http://10.1.2.3'), said('a.rs holds /mnt/photos'), said('b.sh holds 10.0.0.3'), said('c.ts holds photos.example.kr'), ...['postgres://bob:pw@db/x', 'nas.local', 'C:\\\\Users\\\\bob', '0.0.0.0'].map((value) => said(`e.rs holds ${value}`))]);
  const fixed = [{ value: '.*', in: ['a.rs', 'b.sh', 'e.rs'], why: '' }, { value: 'x', why: '' }];
  assert.deepEqual(found(t, files, { fixed }), [said('c.ts holds photos.example.kr'), '"x" is in no code any more: take it out of "fixed"']);
});

test('what a person reads is English in the code, with its Korean in a catalog', (t) => {
  const translated = { in: ['server/crates/cli/src/'], but: [] };
  const files = {
    'server/crates/language/ko/cli.json': '{ "Saved {count} photos": "사진 {count}장 저장", "All of\\nthem": "모두", "What it does": "하는 일", "Gone": "없음" }\n',
    'server/crates/cli/src/a.rs': '/// What it\n/// does\nfn main() {\n    // 한국어 설명\n    say!("Saved {count} photos", count = 1);\n    say!("All \\\n        of\\nthem");\n    say!("New");\n    let old = "저장";\n}\n',
    'server/crates/ops/src/a.rs': 'const LATER: &str = "나중";\n',
  };
  assert.deepEqual(found(t, files, { translated }).filter((line) => /catalog|says/.test(line)), [
    'server/crates/cli/src/a.rs says in Korean what belongs into a catalog: let old = "저장";',
    'server/crates/cli/src/a.rs says what no catalog has: New',
    'server/crates/language/ko/cli.json has what nothing says: Gone',
  ]);
});

test('styles name the tokens and hold no values of their own', (t) => {
  const looks = { tokens: 'ui/tokens.css', of: ['ui/'], copies: ['main.ts'] };
  const dark = '{ --a: #000000; }\n';
  const tokens = `:root { \n--a: #ffffff;\n--size-1: 13px;\n--left: 1px;\n--sign-ok: #111111;\n}\n:root[data-theme='dark'] ${dark}@media (x) { :root:not([data-theme]) ${dark}}\n`;
  const good = { 'ui/tokens.css': tokens, 'main.ts': "const a = '#ffffff';\n", 'ui/a.tsx': "f(`--sign-${name}`, 'p');\n",
    'ui/a.css': 'p { color: var(--a); font-size: var(--size-1); margin: 0 auto 2px 60px; box-shadow: inset 0 0 0 1.5px var(--left); animation: x var(--time, 6s); --time: 1; width: 13px }\n' };
  assert.deepEqual(found(t, good, { looks }), []);
  const own = (style) => found(t, { ...good, 'ui/b.css': `p {\n  ${style};\n}\n` }, { looks });
  for (const [style, use] of [['font-size: 13px', '--size-…'], ['font-weight: 700', '--weight-…'], ['letter-spacing: -0.01em', '--track-…'], ['border-radius: 4px', '--radius-…'], ['gap: 0 12px', '--space-…'], ['margin-top: calc(-1 * 8px)', '--space-…'], ['box-shadow: 0 1px 3px var(--a)', '--shadow-…']])
    assert.deepEqual(own(style), [`ui/b.css:2 ${style.split(':')[0]} has a value of its own: use ${use}`]);
  assert.match(own('transition: color 0.2s')[0], /transition has a value of its own/);
  assert.match(own('color: #abc')[0], /has a color of its own/);
  assert.match(own('color: var(--gone)')[0], /names --gone, which nothing sets/);
  assert.match(found(t, { ...good, 'ui/c.tsx': "const c = '#aabbcc';\n" }, { looks })[0], /ui\/c\.tsx:1 has a color of its own/);
  const parts = (code, own) => found(t, { ...good, 'app/b.tsx': `f();\n${code}\n` }, { looks: { ...looks, of: ['ui/', 'app/'], parts: 'ui/', own } });
  assert.match(parts('const a = <select value={1} />;')[0], /app\/b\.tsx:2 draws a select of its own: use Select of ui\//);
  assert.match(parts('const a = <a className="sui-button" href="/">x</a>;')[0], /draws a button of its own/);
  assert.deepEqual(parts('const a = <img src={b} />;', { 'app/b.tsx': ['img'] }), []);
  assert.match(parts("bridge().command(a);")[0], /app\/b\.tsx:2 reads or sends by itself/);
  assert.match(parts('const a = 1;', { 'app/b.tsx': ['img'] })[0], /draws no img any more/);
  assert.match(found(t, { ...good, 'main.ts': "const a = '#fffffe';\n" }, { looks })[0], /main\.ts has #fffffe/);
  assert.match(found(t, { ...good, 'ui/tokens.css': tokens.replace(':not([data-theme]) { --a: #000000', ':not([data-theme]) { --a: #000001') }, { looks })[0], /two kinds of dark/);
  assert.match(found(t, { ...good, 'ui/tokens.css': tokens.replace('--left', '--left: 1px;\n--more') }, { looks })[0], /--more is named by nothing/);
});

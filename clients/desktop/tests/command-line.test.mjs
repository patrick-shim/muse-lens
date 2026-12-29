// Whatever the screens can ask for, `muselens app` can ask for, too. A new request, screen or
// door without a command fails here. See "명령줄과 기록" in AGENTS.md.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const type = (name) => {
  const text = read('../src/shared/view.ts').split(`export type ${name} =`)[1];
  return text.slice(0, text.search(/;\n\n/));
};
const listed = (kind) =>
  read('../../../server/crates/cli/app-commands.txt')
    .split('\n')
    .flatMap((line) => (line.startsWith(`${kind} `) ? [line.slice(kind.length + 1)] : []))
    .sort();
const quoted = (text) => [...text.matchAll(/'([a-z-]+)'/g)].map((found) => found[1]);

test('every request of the screens has a command', () => {
  const requests = [...type('Command').matchAll(/\btype: ([^;}]+)/g)].flatMap((found) => quoted(found[1]));
  assert.ok(requests.length > 15);
  assert.deepEqual(requests.sort(), listed('command'));
});

test('every screen can be opened by a command', () => {
  assert.deepEqual(quoted(type('Screen')).sort(), listed('screen'));
});

test('the screens have no other door to the app than those the command line has, too', () => {
  const main = readdirSync(new URL('../src/main', import.meta.url), { recursive: true }).filter((name) => /\.c?ts$/.test(name));
  const doors = [...main.map((name) => read(`../src/main/${name}`)).join('\n').matchAll(/ipcMain\s*\.\s*\w+\(\s*([^,]+),/g)].map((found) => found[1]);
  // `trial` is `muselens app photo-trial show`, `dropped` is `muselens app dropped`. `viewport` only says where the page of Instagram is drawn.
  assert.deepEqual(doors.sort(), ["'muselens:command'", "'muselens:dropped'", "'muselens:profiles'", "'muselens:trial'", "'muselens:view'", "'muselens:viewport'"]);
});

test('everything in the menu has a command', () => {
  const actions = /export type MenuAction = ([^;]+);/.exec(read('../src/shared/presentation.ts'))[1];
  // `muselens app open`, `open settings` and `quit`.
  const others = ['open', 'settings', 'quit'];
  for (const action of quoted(actions)) assert.ok(others.includes(action) || listed('command').includes(action), action);
});

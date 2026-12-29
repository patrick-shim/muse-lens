// No test shows a window to whoever uses the computer.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { electron, quiet } from './fixtures/electron.mjs';
import { withoutDock } from './fixtures/without-dock.mjs';

const repo = fileURLToPath(new URL('../../../', import.meta.url));

test('every test starts Electron by way of fixtures/electron.mjs', () => {
  const own = ['fixtures/electron.mjs', 'fixtures/quiet.cjs', 'fixtures/without-dock.mjs', 'quiet.test.mjs'].map((name) => join('clients/desktop/tests', name));
  const files = ['clients/desktop/tests', 'tests', 'ui/tests', 'ui/scripts']
    .flatMap((folder) => readdirSync(join(repo, folder), { recursive: true, withFileTypes: true }))
    .filter((entry) => entry.isFile() && /\.[cm]?[jt]sx?$/.test(entry.name) && !entry.parentPath.includes('node_modules'))
    .map((entry) => relative(repo, join(entry.parentPath, entry.name)))
    .filter((name) => !own.includes(name));
  assert.ok(files.length > 50);
  const seen = [];
  for (const name of files) {
    const text = readFileSync(join(repo, name), 'utf8');
    if (/\b_electron\b|\)\((?:null, )?'electron'\)|call\(null, 'electron'\)|electron\/dist|headless: *false/.test(text)) seen.push(`${name} starts a program that shows windows`);
    if (/\belectron\b[^;]*from '[^']*fixtures\/electron\.mjs'/.test(text) && !/\.\.\.quiet\b/.test(text)) seen.push(`${name} starts Electron without \`quiet\``);
  }
  assert.deepEqual(seen, []);
});

test('a window cannot be seen, and a question ends the test', { skip: process.platform === 'linux' && !process.env.DISPLAY && 'no screen' }, (t) => {
  const folder = mkdtempSync(join(homedir(), '.muselens-test-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const run = (body) => {
    const script = join(folder, 'main.cjs');
    writeFileSync(script, `const { app, BrowserWindow, dialog } = require('electron'); app.whenReady().then(async () => { ${body}; setTimeout(() => app.exit(0), 300); });`);
    return spawnSync(electron, [...quiet, ...(process.platform === 'linux' ? ['--no-sandbox'] : []), `--user-data-dir=${folder}`, script], { timeout: 30_000 }).status;
  };
  // Before it can be seen it is as clear as glass, also where it is shown at once. Linux knows no such window.
  for (const how of ['{}', '{ show: false }'])
    assert.equal(run(`const w = new BrowserWindow(${how}); w.showInactive(); if (process.platform !== 'linux' && w.getOpacity() > 0.02) app.exit(3); if (!w.isVisible()) app.exit(4)`), 0, how);
  assert.equal(run("dialog.showMessageBox({ message: 'x' })"), 87);
});

test('on a Mac the tests use a copy of Electron that the Dock does not know, and leave the package alone', (t) => {
  const folder = mkdtempSync(join(homedir(), '.muselens-test-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const program = join(folder, 'node_modules/electron/dist/Electron.app/Contents/MacOS/Electron');
  mkdirSync(dirname(program), { recursive: true });
  writeFileSync(program, 'program');
  const calls = [];
  const run = (name, ...words) => {
    calls.push(name);
    if (name === '/bin/cp') cpSync(words[1], words[2], { recursive: true });
    else assert.ok(words.at(-1).includes('making-'), 'only the copy is changed');
  };
  const copy = withoutDock(program, '1.0.0', run);
  assert.equal(copy, join(folder, 'node_modules/.cache/muselens-tests/electron-1.0.0/Electron.app/Contents/MacOS/Electron'));
  assert.equal(readFileSync(copy, 'utf8'), 'program');
  assert.deepEqual(calls, ['/bin/cp', '/usr/bin/plutil', '/usr/bin/codesign']);
  assert.equal(withoutDock(program, '1.0.0', run), copy);
  assert.equal(calls.length, 3, 'it is made once');
  // One that could not be finished is not taken for one.
  assert.throws(() => withoutDock(program, '2.0.0', (name, ...words) => { run(name, ...words); if (name.endsWith('codesign')) throw new Error('refused'); }), /refused/);
  assert.ok(!existsSync(join(folder, 'node_modules/.cache/muselens-tests/electron-2.0.0')));
});

test('macOS starts the tests as a program without a place in the Dock', { skip: process.platform !== 'darwin' && 'only macOS' }, () => {
  const { stdout } = spawnSync('/usr/bin/plutil', ['-extract', 'LSUIElement', 'raw', '-o', '-', join(dirname(dirname(electron)), 'Info.plist')], { encoding: 'utf8' });
  assert.equal(stdout.trim(), 'true');
  assert.equal(spawnSync('/usr/bin/codesign', ['--verify', dirname(dirname(dirname(electron)))]).status, 0);
});

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { check, flags } from '../../../scripts/build-paths.mjs';

const machine = { home: join(tmpdir(), 'home of somebody'), env: {} };
const build = join(tmpdir(), 'a build');

async function packaged(t, content) {
  const folder = await mkdtemp(join(tmpdir(), 'scrapper-paths-'));
  t.after(() => rm(folder, { recursive: true, force: true }));
  await mkdir(join(folder, 'helpers'));
  await writeFile(join(folder, 'helpers', 'engine'), content);
  return folder;
}

test('a package that names a folder of the computer is refused, however it is written', async (t) => {
  const inside = join(machine.home, 'project', 'main.rs');
  for (const content of [`\0${inside}\0`, Buffer.from(inside, 'utf16le'), JSON.stringify({ inside }), join(build, 'x')])
    await assert.rejects(check(await packaged(t, content), build, machine), /helpers.engine/);
  await check(await packaged(t, '/Users/runner/work/1/s/onnxruntime.cc /source/main.rs'), build, machine);
});

test('on the machines of GitHub the folder of the build still counts, the home folder does not', async (t) => {
  const github = { ...machine, env: { GITHUB_ACTIONS: 'true' } };
  await check(await packaged(t, join(machine.home, 'work', 'electron.cc')), build, github);
  await assert.rejects(check(await packaged(t, join(build, 'main.rs')), build, github));
  await assert.rejects(check(await packaged(t, join(machine.home, '.cargo', 'registry')), build, github));
});

test('a program made with the flags names no folder', { skip: !hasCompiler() }, async (t) => {
  const folder = await packaged(t, '');
  const source = join(folder, 'source.rs');
  await writeFile(source, 'fn main() { if std::env::args().count() > 9 { panic!() } }');
  const made = async (options) => {
    const output = await packaged(t, '');
    execFileSync('rustc', [...options, '-O', '-Cstrip=symbols', '-o', join(output, 'program'), source]);
    // Windows keeps what a debugger needs in a file beside the program, which no package holds.
    await rm(join(output, 'program.pdb'), { force: true });
    return output;
  };
  const here = { home: folder, env: {} };
  await assert.rejects(check(await made([]), build, here), /program/);
  await check(await made(flags(build, here).split('\x1f')), build, here);
});

function hasCompiler() {
  try { execFileSync('rustc', ['--version'], { stdio: 'ignore' }); return true; } catch { return false; }
}

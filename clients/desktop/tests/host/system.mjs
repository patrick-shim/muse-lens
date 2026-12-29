// A system for the tests of the host: ordinary files and little programs in JavaScript, so
// that the same tests run on macOS, Windows and Linux.
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { lstatSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const desktop = fileURLToPath(new URL('../../', import.meta.url));

export const files = {
  directory(path, create = false) {
    if (create) mkdirSync(path, { recursive: true, mode: 0o700 });
    if (!lstatSync(path).isDirectory()) throw new Error('Not a folder');
  },
  check(path) {
    if (!lstatSync(path).isFile()) throw new Error('Not a file');
  },
  read(path, maximum = 262144) {
    let bytes;
    try {
      bytes = readFileSync(path);
    } catch (error) {
      if (error.code === 'ENOENT') return null;
      throw error;
    }
    if (bytes.length > maximum) throw new Error('Too large');
    return JSON.parse(bytes);
  },
  write(path, value, maximum = 262144) {
    const bytes = Buffer.from(`${JSON.stringify(value, null, 2)}\n`);
    if (bytes.length > maximum) throw new Error('Too large');
    writeFileSync(`${path}.new`, bytes, { mode: 0o600 });
    renameSync(`${path}.new`, path);
  },
};

/**
 * A file or folder of this test is only for its owner. The rights of Windows are not in its
 * mode, and only the engine sets and checks them there: windows-files.mjs looks at that.
 */
export function assertPrivate(info) {
  if (process.platform === 'win32') return;
  assert.equal(info.mode & 0o777, info.isDirectory() ? 0o700 : 0o600);
  assert.equal(info.uid, process.getuid());
}

/** Both ways to end a program. Windows has no signal to ask politely. */
export const endings = {
  signals: [
    { after: 0, by: 'SIGINT' },
    { after: 60_000, by: 'SIGTERM' },
    { after: 70_000, by: 'SIGKILL' },
  ],
  word: [
    { after: 0, by: 'word' },
    { after: 60_000, by: 'SIGKILL' },
  ],
};
const windows = process.platform === 'win32';
export const programs = (kind = windows ? 'word' : 'signals') => ({
  environment: () => (windows ? { SystemRoot: process.env['SystemRoot'] } : { PATH: '/usr/bin:/bin' }),
  endings: endings[kind],
  localPaths: /(?:\/|[a-z]:[\\/]|\\\\)\S+/gi,
});

export const system = {
  name: windows ? 'windows' : 'mac',
  files,
  programs: programs(),
  program: (name) => name,
  captionCommand: () => undefined,
  captionDesk: () => ({
    execute: async () => ({ ok: false, message: 'No caption computers in this test' }),
    refresh() {},
    close() {},
  }),
};

/** The first line of a script under a name of its own, as when the app copies a program. CommonJS. */
export const SCRIPT = '#!/usr/bin/env node\n';
/** For esbuild: a program of a test is a script, which Windows does not start by itself. */
export const startsScripts = {
  name: 'starts-scripts',
  setup(plugin) {
    plugin.onResolve({ filter: /^node:child_process$/ }, (args) =>
      args.namespace === 'scripts' ? { path: args.path, external: true } : { path: args.path, namespace: 'scripts' },
    );
    plugin.onLoad({ filter: /.*/, namespace: 'scripts' }, () => ({
      loader: 'js',
      contents: `import * as real from 'node:child_process';
        import { readFileSync } from 'node:fs';
        const script = (program) => {
          if (program.endsWith('.mjs')) return true;
          try { return readFileSync(program, 'latin1').startsWith(${JSON.stringify(SCRIPT)}); } catch { return false; }
        };
        const by = (start) => (program, args, ...rest) =>
          script(program) ? start(process.execPath, [program, ...args], ...rest) : start(program, args, ...rest);
        const kept = (start) => (...given) => {
          const child = start(...given);
          globalThis[Symbol.for('muselens.test.programs')].add(child);
          return child;
        };
        export const { spawnSync } = real;
        export const execFileSync = by(real.execFileSync);
        export const [execFile, spawn] = [real.execFile, real.spawn].map((start) => kept(by(start)));`,
    }));
  },
};

const started = (globalThis[Symbol.for('muselens.test.programs')] ??= new Set());
/** Ends every program that was started so, and waits for it. Windows removes no folder that one of them uses. */
export async function endPrograms() {
  const running = [...started].filter(({ pid, exitCode, signalCode }) => pid && exitCode === null && signalCode === null);
  started.clear();
  await Promise.all(running.map((child) => {
    child.ref();
    const ended = once(child, 'exit');
    child.kill('SIGKILL');
    return ended;
  }));
}

/** The host for engines that are scripts. */
export const engineOfScripts = () => ofScripts('src/host/engine/engine.ts');
/** A module of the app, bundled here so that it can start scripts on every system. */
export async function ofScripts(file) {
  const { build } = await import('esbuild');
  const { outputFiles } = await build({
    entryPoints: [join(desktop, file)],
    bundle: true,
    write: false,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    logLevel: 'silent',
    plugins: [startsScripts],
  });
  return import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].contents).toString('base64')}`);
}

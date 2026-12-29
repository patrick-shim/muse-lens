// Private files by the access lists of Windows, which only the engine can read and write.
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, isAbsolute, resolve } from 'node:path';
import { ClientFault, parseStrict } from '../base/protocol';
import type { PrivateFiles } from '../base/system';

type Operation = 'check-dir' | 'create-dir' | 'check-file' | 'read' | 'write';
let engine: string | undefined;

/** The engine that keeps the files, once and before the first of them. */
export function filesThrough(executable: string): void {
  if (engine !== undefined || !safePath(executable)) throw new ClientFault('configuration');
  engine = executable;
}

function safePath(path: string): boolean {
  return isAbsolute(path) && resolve(path) === path && !/[\x00-\x1f\x7f]/.test(path);
}

/** Native ACL, held-directory and no-reparse checks are not emulated with POSIX mode bits. */
function invoke(op: Operation, path: string, limit?: number, input?: Buffer): Buffer | null {
  if (!engine || !safePath(path)) throw new ClientFault('configuration');
  const result = spawnSync(engine, ['host-storage', op, path, ...(limit ? [String(limit)] : [])], {
    cwd: dirname(engine),
    windowsHide: true,
    // The first start on a new computer waits until its virus scanner looked at the engine.
    timeout: 30_000,
    maxBuffer: (limit ?? 4096) + 1,
    ...(input ? { input } : {}),
    stdio: ['pipe', 'pipe', 'ignore'],
  });
  if (!result.error && result.status === 2 && op === 'read' && result.stdout.length === 0)
    return null;
  if (result.error || result.status !== 0 || (op !== 'read' && result.stdout.length !== 0))
    throw new ClientFault('configuration');
  return result.stdout;
}

function directory(path: string, create = false): void {
  invoke(create ? 'create-dir' : 'check-dir', path);
}
function check(path: string): void {
  invoke('check-file', path);
}
function read(path: string, maximum = 262144): unknown | null {
  const bytes = invoke('read', path, maximum);
  if (bytes === null) return null;
  try {
    return parseStrict(new TextDecoder('utf-8', { fatal: true }).decode(bytes), maximum + 1);
  } catch {
    throw new ClientFault('configuration');
  }
}
function write(path: string, value: unknown, maximum = 262144): void {
  invoke('write', path, maximum, Buffer.from(JSON.stringify(value) + '\n'));
}
export const files: PrivateFiles = { directory, check, read, write };

/**
 * The folder of the caption program. Asking the engine for each file would stop the window for a
 * moment, and these are read every few seconds. The folder itself lets nobody else in, and the
 * program checks what it uses.
 */
export const captionFiles: PrivateFiles = {
  ...files,
  read(path, maximum = 262144) {
    if (!existsSync(path)) return null;
    if (statSync(path).size > maximum) throw new ClientFault('configuration');
    return parseStrict(readFileSync(path, 'utf8'), maximum + 1);
  },
};

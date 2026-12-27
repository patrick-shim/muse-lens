// Private files by the owner and the rights that macOS keeps for each of them.
import {
  closeSync,
  constants,
  existsSync,
  fstatSync,
  fsyncSync,
  lstatSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  unlinkSync,
  writeFileSync,
  type Stats,
} from 'node:fs';
import { execFileSync } from 'node:child_process';
import { dirname, isAbsolute, join, parse, resolve } from 'node:path';
import { randomUUID } from 'node:crypto';
import { ClientFault, parseStrict } from '../protocol';
import type { PrivateFiles } from '../system';

function directory(path: string, create = false): void {
  if (!isAbsolute(path) || resolve(path) !== path) throw new ClientFault('configuration');
  let parent = parse(path).root;
  for (const part of path.slice(parent.length).split('/').filter(Boolean)) {
    parent = join(parent, part);
    if (create && !existsSync(parent)) mkdirSync(parent, { mode: 0o700 });
    const s = lstatSync(parent);
    if (!s.isDirectory() || s.isSymbolicLink() || (s.mode & 0o022) !== 0)
      throw new ClientFault('configuration');
  }
  const s = lstatSync(path);
  if (s.uid !== process.getuid?.() || (s.mode & 0o777) !== 0o700)
    throw new ClientFault('configuration');
}
/** One plain file of the owner, with one name. */
function owned(s: Stats): boolean {
  return s.isFile() && s.nlink === 1 && s.uid === process.getuid?.() && (s.mode & 0o077) === 0;
}
function check(path: string): void {
  directory(dirname(path));
  if (!owned(lstatSync(path))) throw new ClientFault('configuration');
}
function read(path: string, maximum = 262144): unknown | null {
  directory(dirname(path));
  if (!existsSync(path)) return null;
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    const before = fstatSync(fd),
      visible = lstatSync(path);
    if (
      !owned(before) ||
      before.size > maximum ||
      before.ino !== visible.ino ||
      before.dev !== visible.dev
    )
      throw new ClientFault('configuration');
    const data = readFileSync(fd),
      after = fstatSync(fd),
      current = lstatSync(path);
    if (
      before.ino !== after.ino ||
      before.dev !== after.dev ||
      before.size !== after.size ||
      before.mtimeMs !== after.mtimeMs ||
      before.ctimeMs !== after.ctimeMs ||
      current.ino !== after.ino ||
      current.dev !== after.dev
    )
      throw new ClientFault('configuration');
    return parseStrict(data.toString('utf8'), maximum + 1);
  } finally {
    closeSync(fd);
  }
}
function write(path: string, value: unknown, maximum = 262144): void {
  directory(dirname(path));
  const bytes = Buffer.from(JSON.stringify(value) + '\n');
  if (bytes.length > maximum) throw new ClientFault('configuration');
  if (existsSync(path)) check(path);
  const stage = join(dirname(path), `.atomic-${randomUUID()}.tmp`);
  let fd: number | undefined;
  try {
    fd = openSync(
      stage,
      constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW,
      0o600,
    );
    writeFileSync(fd, bytes);
    fsyncSync(fd);
    closeSync(fd);
    fd = undefined;
    directory(dirname(path));
    renameSync(stage, path);
    const folder = openSync(
      dirname(path),
      constants.O_RDONLY | constants.O_DIRECTORY | constants.O_NOFOLLOW,
    );
    try {
      fsyncSync(folder);
    } finally {
      closeSync(folder);
    }
  } finally {
    if (fd !== undefined) closeSync(fd);
    if (existsSync(stage)) unlinkSync(stage);
  }
}
export const files: PrivateFiles = { directory, check, read, write };

const legacyPreferenceTypes = {
  bootstrapPath: 'string',
  selectedServerProfile: 'string',
  workspaceLayout: 'string',
  theme: 'string',
  motion: 'string',
} as const;

/** UserDefaults may contain opaque data and dates outside our scalar settings. */
export function earlierSettings(): Record<string, unknown> {
  let plist: Buffer;
  try {
    plist = execFileSync(
      '/usr/bin/defaults',
      ['export', 'kr.co.neostation.InstagramScrapper', '-'],
      {
        timeout: 2000,
        maxBuffer: 262144,
        stdio: ['ignore', 'pipe', 'ignore'],
      },
    );
  } catch {
    // A missing defaults domain is an ordinary first launch.
    return {};
  }
  if (plist.length > 262144) throw new ClientFault('configuration');
  const run = (args: string[], maximum = 4096): string =>
    execFileSync('/usr/bin/plutil', args, {
      input: plist,
      timeout: 2000,
      maxBuffer: maximum,
      stdio: ['pipe', 'pipe', 'ignore'],
    }).toString('utf8');
  try {
    run(['-lint', '-s', '-']);
  } catch {
    throw new ClientFault('configuration');
  }
  const values: Record<string, unknown> = {};
  for (const [key, expected] of Object.entries(legacyPreferenceTypes)) {
    let type: string;
    try {
      type = run(['-type', key, '-']).trim();
    } catch (error: unknown) {
      // The already validated plist and fixed key paths make exit 1 a missing key.
      if (error !== null && typeof error === 'object' && 'status' in error && error.status === 1)
        continue;
      throw new ClientFault('configuration');
    }
    if (type !== expected) {
      // Preserve the existing host-file precedence before rejecting this value.
      if (key === 'bootstrapPath') values[key] = null;
      continue;
    }
    let value: string;
    try {
      value = run(['-extract', key, 'raw', '-expect', expected, '-n', '-o', '-', '-']);
    } catch {
      throw new ClientFault('configuration');
    }
    values[key] = value;
  }
  return values;
}

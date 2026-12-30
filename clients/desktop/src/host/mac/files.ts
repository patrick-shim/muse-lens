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
import { dirname, isAbsolute, join, parse, resolve } from 'node:path';
import { randomUUID } from 'node:crypto';
import { ClientFault, parseStrict } from '../base/protocol';
import type { PrivateFiles } from '../base/system';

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

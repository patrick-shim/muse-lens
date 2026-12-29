// A small file of JSON that the app keeps for itself. The app starts whatever became of it:
// a file that cannot be read is put aside, and the one before it is taken instead.
import { closeSync, existsSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';

export type Fields = Record<string, unknown>;
export const isFields = (value: unknown): value is Fields => typeof value === 'object' && value !== null && !Array.isArray(value);

/** Told when a file could not be read: what was taken instead, and the name of the one put aside. */
export type Unreadable = (instead: 'before' | 'lost', aside?: string) => void;

/** What is in the file. Its callers check each field: another version may have written it. */
export function readSmall(path: string, tell: Unreadable = () => undefined): Fields {
  let wrong = false;
  let aside: string | undefined;
  for (const file of [path, `${path}.last`]) {
    const text = readHeld(file);
    if (text === null) continue;
    if (text === undefined) {
      wrong = true;
      continue;
    }
    try {
      const value: unknown = JSON.parse(text);
      if (isFields(value)) {
        if (wrong) tell('before', aside);
        return value;
      }
    } catch {
      // The same as another shape.
    }
    wrong = true;
    const kept = putAside(file);
    aside ??= kept;
    console.error(kept ? `Not readable, put aside as ${kept}: ${file}` : `Not readable: ${file}`);
  }
  if (wrong) tell('lost', aside);
  return {};
}

/** `null`: there is none. The one before it is older, so a file that another program holds is worth half a second. */
function readHeld(file: string): string | null | undefined {
  for (let left = 5; ; left -= 1) {
    try {
      return readFileSync(file, 'utf8');
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      if (!left) {
        console.error('Not read', error);
        return undefined;
      }
      pause();
    }
  }
}

function pause() {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
}

// What another program held up, by its file: on Windows a virus scanner or a backup can keep a
// file open for a moment. Only the newest value of a file counts.
const waiting = new Map<string, { value: unknown; tries: number; timer: NodeJS.Timeout }>();
const PAUSES = [50, 100, 200, 400, 800, 1600, 5000];

const LASTING = PAUSES.length - 1;

/** After a power cut either this value is there or the one before it, never a part of one. */
export function writeSmall(path: string, value: unknown) {
  // Many saves at once are not many tries.
  attempt(path, value, waiting.get(path)?.tries ?? 0);
}

function attempt(path: string, value: unknown, tries: number) {
  const before = waiting.get(path);
  const said = before !== undefined && before.tries >= LASTING;
  clearTimeout(before?.timer);
  waiting.delete(path);
  const error = write(path, value);
  if (!error) {
    if (said) console.error(`Written in the end: ${path}`);
    return;
  }
  // Said once, and only of what lasts.
  if (tries >= LASTING && !said) console.error(`Not written, tried again every ${PAUSES[LASTING]! / 1000} seconds: ${path}`, error);
  const timer = setTimeout(() => attempt(path, value, tries + 1), PAUSES[Math.min(tries, LASTING)]);
  // It keeps no app open. That one asks for the last tries itself.
  timer.unref();
  waiting.set(path, { value, tries, timer });
}

/** The last tries before the app ends. It waits for at most half a second. */
export function writeWaiting() {
  for (let left = 5; ; left -= 1) {
    for (const [path, { value, timer }] of waiting) {
      const error = write(path, value);
      if (error && left) continue;
      clearTimeout(timer);
      waiting.delete(path);
      if (error) console.error(`Not written, and the app ends: ${path}`, error);
    }
    if (!waiting.size) return;
    pause();
  }
}

function write(path: string, value: unknown): unknown {
  try {
    mkdirSync(dirname(path), { recursive: true });
    const file = openSync(`${path}.next`, 'w', 0o600);
    try {
      writeFileSync(file, JSON.stringify(value));
      // Without it a name can be on the disk before the bytes are.
      fsyncSync(file);
    } finally {
      closeSync(file);
    }
    try {
      renameSync(path, `${path}.last`);
    } catch {
      // There is none yet, or it is held up as well. The new value matters more.
    }
    renameSync(`${path}.next`, path);
    return null;
  } catch (error) {
    return error;
  }
}

const MOST_BROKEN = 9;

/**
 * Never over one from before: it may hold what somebody still needs. Only on a disk that breaks
 * them again and again the last one is replaced. Gives back its name.
 */
function putAside(file: string): string | undefined {
  let to = `${file}.broken`;
  for (let number = 2; existsSync(to) && number <= MOST_BROKEN; number += 1) to = `${file}.broken-${number}`;
  try {
    renameSync(file, to);
    return basename(to);
  } catch (error) {
    console.error('Not moved', error);
    return undefined;
  }
}

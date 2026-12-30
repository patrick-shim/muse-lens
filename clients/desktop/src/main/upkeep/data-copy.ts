// The first start of a new version keeps a copy of what the version before it left: the
// connection, the Instagram login, settings and stopped work. The copy lies beside the data
// folder, so going back to the earlier app is putting it back. Nothing else reads it.
import { execFileSync } from 'node:child_process';
import { constants, cpSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { readdir, rm } from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';

/** Chromium makes these again by itself, and locks only mean something to a running app.
 * The photos of a trial go with the trial, and those that were not saved after two weeks. */
const again = /^(?:.*Cache|Service Worker|Crashpad|crashes|logs|blob_storage|Singleton.*|lockfile|Control|reports|photo-trial|dropped-photos)$/i;

/**
 * The updater was putting the data of the earlier version back when the power went. Then no
 * data folder is there, and a new empty one must not take its place.
 */
export function finishPutBack(data: string) {
  if (existsSync(data)) return;
  let trial: { copy?: string; had_copy?: boolean };
  try {
    trial = JSON.parse(readFileSync(join(`${data}-updates`, 'trial.json'), 'utf8')) as typeof trial;
  } catch {
    return;
  }
  if (trial.copy && !trial.had_copy && existsSync(trial.copy)) renameSync(trial.copy, data);
}

export function copyBefore(version: string, data: string, hadData: boolean): string | undefined {
  const copy = `${data}-before-${version}`;
  if (existsSync(copy)) return undefined;
  if (!hadData) {
    // Nothing came before. The empty folder says so at the next start.
    mkdirSync(copy, { recursive: true, mode: 0o700 });
    return undefined;
  }
  for (let attempt = 1; ; attempt++) {
    try {
      wholeCopy(data, copy);
      return copy;
    } catch (error: unknown) {
      // The caption worker of the Mac and virus scanners touch single files at any moment.
      if (attempt === 5) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);
    }
  }
}

/** Until the updater has confirmed a new version, it may still put a copy back. */
export const updateIsOpen = (data: string) => existsSync(join(`${data}-updates`, 'trial.json'));

/**
 * Once this version works, only the copy that it made itself is of use: each is as large as the
 * data. Copies of later versions stay, as this may be an earlier app that was installed again.
 * So does whatever has another name, and everything when there were no data to copy: then an
 * older copy may hold the only login that is left. Gives back what went.
 */
export async function forgetCopies(version: string, data: string): Promise<string[]> {
  const own = `${basename(data)}-before-${version}`;
  const made = await readdir(join(dirname(data), own)).catch(() => []);
  if (updateIsOpen(data) || !made.length) return [];
  const gone: string[] = [];
  for (const entry of await readdir(dirname(data), { withFileTypes: true })) {
    const { name } = entry;
    if (!entry.isDirectory() || name === own || !name.startsWith(`${basename(data)}-before-`)) continue;
    const of = /^(\d+(?:\.\d+)*)(?:-trial)?(?:-former)?(?:\.partial)?$/.exec(name.slice(basename(data).length + 8))?.[1];
    if (!of || later(of, version)) continue;
    try {
      await rm(join(dirname(data), name), { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
      gone.push(name);
    } catch (error: unknown) {
      // Something holds a file of it. The next start tries again.
      console.error(error);
    }
  }
  return gone;
}

function later(one: string, other: string): boolean {
  const [a, b] = [one, other].map((version) => version.replace(/-.*/, '').split('.').map(Number)) as [number[], number[]];
  const at = a.findIndex((part, place) => part !== (b[place] ?? 0));
  return at >= 0 && a[at]! > (b[at] ?? 0);
}

/** Only a whole copy gets the name. What an interrupted start left is made anew. */
function wholeCopy(data: string, copy: string) {
  const partial = `${copy}.partial`;
  rmSync(partial, { recursive: true, force: true });
  try {
    mkdirSync(partial, { mode: 0o700 });
    // The engine refuses a data folder that others may open, also after it was put back.
    // Some computers give a new folder rights of its own, to all administrators as well. They
    // become inherited ones, which the second line then takes away.
    if (process.platform === 'win32') {
      icacls(partial, '/reset');
      icacls(partial, '/inheritance:r', '/grant:r', `${owner()}:(OI)(CI)F`, '*S-1-5-18:(OI)(CI)F');
    }
    cpSync(data, partial, {
      recursive: true,
      preserveTimestamps: true,
      verbatimSymlinks: true,
      mode: constants.COPYFILE_FICLONE,
      filter: (source) => source === data || !again.test(basename(source)),
    });
    if (process.platform === 'win32') icacls(partial, '/setowner', owner(), '/T', '/Q');
    renameSync(partial, copy);
  } catch (error: unknown) {
    rmSync(partial, { recursive: true, force: true });
    throw error;
  }
}

const owner = () => `${process.env['USERDOMAIN']}\\${process.env['USERNAME']}`;
function icacls(...args: string[]) {
  const program = join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32', 'icacls.exe');
  execFileSync(program, args, { stdio: 'ignore', windowsHide: true });
}

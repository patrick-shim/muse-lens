// The first start of a new version keeps a copy of what the version before it left: the
// connection, the Instagram login, settings and stopped work. The copy lies beside the data
// folder, so going back to the earlier app is putting it back. Nothing else reads it.
import { execFileSync } from 'node:child_process';
import { constants, cpSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { basename, join } from 'node:path';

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

/** Only a whole copy gets the name. What an interrupted start left is made anew. */
function wholeCopy(data: string, copy: string) {
  const partial = `${copy}.partial`;
  rmSync(partial, { recursive: true, force: true });
  try {
    mkdirSync(partial, { mode: 0o700 });
    // The engine refuses a data folder that others may open, also after it was put back.
    if (process.platform === 'win32')
      icacls(partial, '/inheritance:r', '/grant:r', `${owner()}:(OI)(CI)F`, '*S-1-5-18:(OI)(CI)F');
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

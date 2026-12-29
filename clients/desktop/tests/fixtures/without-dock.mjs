// macOS puts a program into the Dock before its first line runs, unless its bundle says otherwise.
// So tests on a Mac use a copy of Electron that says so. The one of the package stays as it is.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, renameSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';

const call = (program, ...words) => execFileSync(program, words, { stdio: ['ignore', 'ignore', 'pipe'] });

/** `program` is .../electron/dist/Electron.app/Contents/MacOS/Electron. Gives that of the copy, which is made once for each version. */
export function withoutDock(program, version, run = call) {
  const inside = join('Contents', 'MacOS', 'Electron');
  const original = dirname(dirname(dirname(program)));
  // Beside the packages, so that it goes with them.
  const folder = join(dirname(dirname(dirname(original))), '.cache', 'muselens-tests');
  const copy = join(folder, `electron-${version}`, 'Electron.app');
  if (existsSync(join(copy, inside))) return join(copy, inside);
  const making = join(folder, `making-${process.pid}`);
  mkdirSync(making, { recursive: true });
  try {
    const app = join(making, 'Electron.app');
    try {
      // As a clone, which takes no room of its own. Not every disk can.
      run('/bin/cp', '-cR', original, app);
    } catch {
      rmSync(app, { recursive: true, force: true });
      run('/bin/cp', '-R', original, app);
    }
    run('/usr/bin/plutil', '-replace', 'LSUIElement', '-bool', 'true', join(app, 'Contents', 'Info.plist'));
    // The seal of the bundle covers that file.
    run('/usr/bin/codesign', '--force', '--sign', '-', '--preserve-metadata=entitlements,flags', app);
    try {
      renameSync(making, dirname(copy));
    } catch (error) {
      // Another test was faster.
      if (!existsSync(join(copy, inside))) throw error;
    }
  } finally {
    rmSync(making, { recursive: true, force: true });
  }
  return join(copy, inside);
}

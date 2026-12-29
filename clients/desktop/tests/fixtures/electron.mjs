// The only way for a test to start Electron: with `quiet`, which keeps its windows from the
// screen of whoever uses the computer. tests/quiet.test.mjs sees to it.
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { withoutDock } from './without-dock.mjs';

const find = createRequire(import.meta.url);
const mac = process.platform === 'darwin';

/** The program. Its first arguments have to be those of `quiet`. */
export const electron = mac ? withoutDock(find('electron'), find('electron/package.json').version) : find('electron');
export const quiet = [
  '-r', fileURLToPath(new URL('quiet.cjs', import.meta.url)),
  // Or macOS asks its owner whether this program may use the key of another.
  ...(mac ? ['--use-mock-keychain'] : []),
];
export async function launch({ args, ...options }) {
  const { _electron } = await import('playwright');
  return _electron.launch({ executablePath: electron, args: [...quiet, ...args], ...options });
}
/**
 * Covering a window, or another desktop, cannot be tried without being seen. Linux has a screen of
 * its own for tests. On another computer only who sits there may ask for it.
 */
export const maySeeWindows = process.platform === 'linux' || process.env.MUSELENS_TESTS_MAY_SHOW === '1';

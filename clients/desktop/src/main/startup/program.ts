/** What was started: the installed app or a copy beside it, by whom, and where its programs are. */
import { app } from 'electron';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { host as nativeHost } from '#host';
import type { ProgramName } from '../../host/base/programs';

export const root = app.getAppPath();
export const { version } = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')) as { version: string };
export const helpers = app.isPackaged
  ? process.platform === 'darwin'
    ? join(dirname(process.resourcesPath), 'Helpers')
    : join(process.resourcesPath, 'helpers')
  : (process.env['MUSELENS_HELPERS'] ?? '');
export const program = (name: ProgramName) => join(helpers, nativeHost.program(name));
export const ENGINE = program('engine');

/** Only the tests set it: a copy that is not installed looks for updates this often. */
export const trying = app.isPackaged ? 0 : Number(process.env['MUSELENS_UPDATES'] ?? 0);
/**
 * A copy that tests or a developer run beside the installed app has no icon in the Dock, the menu
 * bar or beside the clock, where it would be taken for that one. Tests on Linux have a screen of their own.
 */
export const hasIcons = app.isPackaged || process.platform === 'linux' || process.env.MUSELENS_TESTS_MAY_SHOW === '1';

const RESTARTED = ['--updated', '--not-updated'];
export const isAsked = (flag: '--hidden' | '--show' | '--updated' | '--not-updated') => process.argv.includes(flag);
/** After an update, or after one that could not be put in place. */
export const restarted = RESTARTED.some((flag) => process.argv.includes(flag));
/** The system, an update or the command line started the app, and not the owner. */
export const startedAlone = () =>
  isAsked('--hidden') || restarted || (process.platform === 'darwin' && app.getLoginItemSettings().wasOpenedAtLogin);

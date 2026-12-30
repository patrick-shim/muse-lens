/** The app from its first line on. What each step does is in `startup/`. */
import { app, protocol } from 'electron';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../shared/release';
import { say } from '../shared/words/say';
import { isAlone } from './startup/alone';
import { type DataFolder, openData } from './startup/data-folder';
import { hasIcons, trying, version } from './startup/program';
import { endsSafely } from './startup/quitting';
import { Running } from './startup/running';
import { start } from './startup/start';
import { Trouble } from './startup/trouble';
import { createUpdater } from './startup/updating';
import { copyBefore } from './upkeep/data-copy';
import { StartRefused } from './upkeep/start-refused';
import { StartTimes } from './upkeep/start-times';

const times = new StartTimes(process.getCreationTime());
times.done('program');
const trouble = new Trouble();
const running = new Running(trouble);
trouble.watch((words) => running.engine?.tell(words));

app.setName(PRODUCT_NAME);
app.setAboutPanelOptions({ applicationName: PRODUCT_NAME, applicationVersion: CLIENT_VERSION, version: String(CLIENT_BUILD) });
let folder: DataFolder | undefined;
try {
  folder = openData(trouble);
} catch (error: unknown) {
  trouble.cannotStart(error, error instanceof StartRefused ? error.why : '');
}
if (process.platform === 'win32') app.setAppUserModelId('kr.co.neostation.MuseLens');
protocol.registerSchemesAsPrivileged([{ scheme: 'app', privileges: { standard: true, secure: true } }]);
times.done('folder');

// From here on things happen while the lines below are still to come, and in the built program a
// line that has not come yet is only `undefined`. So nothing here is used above its own line,
// which `npm run check` sees to.
const alone = !!folder && (await isAlone(folder.operations, folder.log));
if (folder && alone) {
  // Beside somebody who uses this Mac a test neither comes to the front nor into the Dock.
  if (!hasIcons) app.setActivationPolicy?.('accessory');
  if (app.isPackaged || trying) {
    running.updater = createUpdater(running, folder.data, folder.log);
    running.updater.begin();
  }
  // Before Chromium opens the login, and only while no other copy of the app runs.
  try {
    copyBefore(version, folder.data, folder.hadData);
  } catch (error: unknown) {
    const full = (error as NodeJS.ErrnoException).code === 'ENOSPC';
    trouble.cannotStart(
      error,
      full
        ? say('The copy for going back to the earlier version could not be made. Free some disk space and open the app again. ')
        : say('The copy for going back to the earlier version could not be made. Open the app again in a moment. '),
    );
  }
}
times.done('alone');

endsSafely(running, folder);
// Why a page of Instagram or a helping process of Chromium ended. The engine opens the page again.
app.on('web-contents-created', (_event, contents) => {
  contents.on('input-event', (_input, input) => running.window?.input(contents, input));
  contents.on('render-process-gone', (_gone, { reason, exitCode }) => {
    if (contents !== running.window?.host.webContents) trouble.log?.write('WARN', { code: 'page_ended', reason, exit_code: exitCode });
  });
});
app.on('child-process-gone', (_event, { type, name, reason, exitCode }) => {
  if (reason !== 'clean-exit') trouble.log?.write('WARN', { code: 'process_ended', type, name, reason, exit_code: exitCode });
});
app.on('activate', () => running.open());
app.on('second-instance', (_event, words) => words.includes('--hidden') || running.open());
void app
  .whenReady()
  .then(() => (folder && alone && !trouble.failed ? start({ running, folder, trouble, times }) : undefined))
  .catch(trouble.cannotStart);

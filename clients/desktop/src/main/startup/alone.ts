/** The app runs once on a computer. A second start leaves the work to the first one and ends. */
import { app, dialog } from 'electron';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../../shared/release';
import { say } from '../../shared/words/say';
import type { Log } from '../logs/log';
import { runsSilently } from '../upkeep/second-start';
import { isAsked } from './program';

export async function isAlone(operations: string, log: Log): Promise<boolean> {
  if (await runsSilently(operations)) {
    log.write('WARN', { code: 'second_start_refused', version: CLIENT_VERSION, build: CLIENT_BUILD });
    if (app.isPackaged && !isAsked('--hidden'))
      dialog.showErrorBox(
        say('{product} is open already', { product: PRODUCT_NAME }),
        say('The app that is open is busy and does not answer yet. It was not opened anew, so that its work is not cut off. Open it again in a moment.'),
      );
    app.exit(1);
    return false;
  }
  if (app.requestSingleInstanceLock()) return true;
  // The app that runs already was told and shows itself.
  log.write('INFO', { code: 'already_running', version: CLIENT_VERSION });
  app.exit(0);
  return false;
}

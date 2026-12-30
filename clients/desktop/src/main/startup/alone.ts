/** The app runs once on a computer. A second start leaves the work to the first one and ends. */
import { app, dialog } from 'electron';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../../shared/release';
import type { Log } from '../logs/log';
import { runsSilently } from '../upkeep/second-start';
import { isAsked } from './program';

export async function isAlone(operations: string, log: Log): Promise<boolean> {
  if (await runsSilently(operations)) {
    log.write('WARN', { code: 'second_start_refused', version: CLIENT_VERSION, build: CLIENT_BUILD });
    if (app.isPackaged && !isAsked('--hidden'))
      dialog.showErrorBox(
        `${PRODUCT_NAME} 앱이 이미 켜져 있습니다`,
        '켜져 있는 앱이 바빠서 아직 대답하지 않습니다. 하던 일을 끊지 않으려고 새로 열지 않았습니다. 잠시 뒤 다시 열어 주세요.',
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

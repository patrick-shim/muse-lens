/** The folder with all that the app keeps, and the log in it. */
import { app } from 'electron';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { host as nativeHost } from '#host';
import { speak } from '../../../../../ui/src/words/language';
import { CLIENT_VERSION } from '../../shared/release';
import { CentralLog } from '../logs/central';
import { Log } from '../logs/log';
import { keptLanguage, SETTINGS } from '../server/app-settings';
import { finishPutBack } from '../upkeep/data-copy';
import { checkFolder } from '../upkeep/start-refused';
import { ENGINE, helpers } from './program';
import type { Trouble } from './trouble';

export type DataFolder = {
  data: string;
  /** Something was there before this start. */
  hadData: boolean;
  /** The private folder for what the app itself keeps. */
  operations: string;
  log: Log;
  central: CentralLog;
};

/** Before Electron opens anything of its own in it. */
export function openData(trouble: Trouble): DataFolder {
  const wanted = app.isPackaged ? undefined : process.env['MUSELENS_DATA'];
  // It would be the folder of the app that is installed here.
  if (!app.isPackaged && !wanted) throw new Error('A copy that is not installed needs MUSELENS_DATA');
  const data = checkFolder(ENGINE, wanted);
  finishPutBack(data);
  const hadData = existsSync(data);
  const { operations, userData } = nativeHost.prepare(helpers, data);
  const log = new Log(join(operations, 'logs'));
  trouble.log = log;
  const central = new CentralLog(join(operations, 'logs'), CLIENT_VERSION);
  log.also = central.own;
  log.elsewhere = central.has;
  app.setPath('userData', userData);
  // Also what stops the start is told in it.
  const language = keptLanguage(join(userData, SETTINGS));
  if (language) speak(language);
  app.setPath('sessionData', userData);
  app.setPath('crashDumps', join(operations, 'crashes'));
  app.setAppLogsPath(join(operations, 'logs'));
  return { data, hadData, operations, log, central };
}

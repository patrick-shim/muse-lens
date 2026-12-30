/** What went wrong: it is kept in the log, and the owner is told when the app cannot start. */
import { app, dialog, Notification } from 'electron';
import { format } from 'node:util';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../../shared/release';
import { say } from '../../shared/words/say';
import type { Log } from '../logs/log';
import { startedAlone } from './program';

export class Trouble {
  /** Its folder is known only after the data was found. */
  log: Log | undefined;
  /** The app did not start, and only its last words are left. */
  failed = false;

  /** Keeps what went wrong in the log. */
  readonly keep = (error: unknown, code = 'error') => {
    const text = format(error);
    process.stderr.write(`${text}\n`);
    this.log?.write('ERROR', { code, version: CLIENT_VERSION, build: CLIENT_BUILD, message: text.slice(0, 4_000) });
  };

  /** `tell` says to the owner that the app goes on. */
  watch(tell: (words: string) => void) {
    // Nobody sees the output of an installed app, so every part of it that reports an error is kept.
    console.error = (...what: unknown[]) => this.keep(format(...what));
    // Electron would open a window for it that stops the whole process, and with it the work. A
    // second start of the app then finds no answer and ends this one.
    process.on('uncaughtException', (error) => {
      this.keep(error);
      tell(say('Something went wrong, but the app keeps working. The details are in the log file.'));
    });
    process.on('unhandledRejection', (error) => this.keep(error));
  }

  /** Nothing was changed, and the owner is told so. */
  readonly cannotStart = (error: unknown, why = '') => {
    this.keep(error, 'cannot_start');
    // The message waits for the owner, so another start of the app must not wait for this one.
    app.releaseSingleInstanceLock();
    this.failed = true;
    const title = say('{product} could not start', { product: PRODUCT_NAME });
    const body = say('{why}The photos, the sign-in and the work to continue with are as they were.', { why });
    if (!app.isPackaged) return app.exit(1);
    if (!startedAlone()) {
      dialog.showErrorBox(title, body);
      return app.exit(1);
    }
    // Nobody is at the app, so nothing comes before what the owner does now.
    void app.whenReady().then(async () => {
      const last = new Notification({ title, body });
      last.show();
      await new Promise((done) => setTimeout(done, 5_000));
      app.exit(1);
    });
  };
}

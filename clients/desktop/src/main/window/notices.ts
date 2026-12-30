/** What the system tells the owner in the name of the app. */
import { app, Notification } from 'electron';
import type { Screen } from '../../shared/view';
import type { Log } from '../logs/log';

export class Notices {
  readonly #log: () => Log | undefined;
  readonly #open: (screen: Screen) => void;
  /** A notification is kept until it is gone, or the system may drop its click. */
  #shown: Notification | undefined;

  constructor(log: () => Log | undefined, open: (screen: Screen) => void) {
    this.#log = log;
    this.#open = open;
  }

  /** It never brings the window up. Only a click on it does. */
  notify(title: string, body: string, screen: Screen = 'collect', cause?: string) {
    this.#log()?.write('INFO', { code: 'notified', title, cause });
    // For a notification Electron puts a shortcut into the Start menu of Windows and itself into
    // the registry, in the name of the app. A copy that is not installed leaves the computer as it was.
    if (!app.isPackaged || !Notification.isSupported()) return;
    this.#shown = new Notification({ title, body });
    this.#shown.on('click', () => this.#open(screen));
    this.#shown.show();
  }
}

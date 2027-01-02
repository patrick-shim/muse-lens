/** What follows every change of the app: its page, its icons, the sleep of the computer and what the owner is told. */
import { app, nativeTheme, powerSaveBlocker } from 'electron';
import { keepsAwake, longRuns, type MenuAction, progressShare } from '../../shared/presentation';
import type { AppView } from '../../shared/view';
import { LoginItem } from '../base/login-item';
import type { Own } from '../base/own';
import type { EngineBackend } from '../collecting/engine-backend';
import { type Log, runInto } from '../logs/log';
import { forgetCopies, updateIsOpen } from '../upkeep/data-copy';
import { Alarms } from '../window/alarms';
import type { AppWindow } from '../window/app-window';
import type { Notices } from '../window/notices';
import { TrayIcon } from '../window/tray';
import { hasIcons, version } from './program';

/** How often it looks when nothing changes, as some things are told only once they last. */
const ALARMS_LOOK = 30_000;

export type Followed = {
  engine: EngineBackend;
  window: AppWindow;
  notices: Notices;
  own: Own;
  log: Log;
  data: string;
  act(action: MenuAction): void;
  /** Makes the menu of the app in the language of now. */
  menu(): void;
};

export class Follower {
  readonly #parts: Followed;
  readonly #tray: TrayIcon | undefined;
  /** None for a copy that is not installed. */
  readonly #loginItem: LoginItem | undefined;
  /** What the owner has to do is told by it alone. */
  #alarms: Alarms | undefined;
  #awake: number | undefined;
  #copiesLeft = false;
  readonly #longRunEnded = longRuns();
  #last: AppView;

  constructor(parts: Followed) {
    this.#parts = parts;
    const { engine, own, log } = parts;
    this.#last = engine.view();
    if (hasIcons) this.#tray = new TrayIcon(this.#last, parts.act);
    if (app.isPackaged)
      this.#loginItem = new LoginItem({ app, platform: process.platform, own, log: (level, fields) => log.write(level, fields), tell: (words) => engine.tell(words) });
    const note = runInto(log);
    note(this.#last);
    engine.subscribe((view) => {
      this.#follow(this.#last, view);
      note(view);
      this.#leaveCopies(view);
      this.#last = view;
    });
  }

  /** From now on the owner is also told what lasts. */
  alarm(path: string) {
    const { engine, notices } = this.#parts;
    this.#alarms = new Alarms(({ key, title, body, screen }) => notices.notify(title, body, screen, key), path);
    setInterval(() => this.#alarms?.look(engine.view()), ALARMS_LOOK).unref();
    this.#follow(this.#last, this.#last);
  }
  close() {
    this.#tray?.destroy();
  }

  #follow(before: AppView, view: AppView) {
    const { window, notices, menu } = this.#parts;
    if (before.settings.language !== view.settings.language) menu();
    window.send('muselens:changed', view);
    if (!window.host.isDestroyed()) {
      const share = progressShare(view.run);
      window.host.setProgressBar(share, {
        mode: share === 2 ? 'indeterminate' : view.run.state === 'working' ? 'normal' : 'paused',
      });
    }
    this.#tray?.update(view);
    nativeTheme.themeSource = view.settings.theme;
    if (keepsAwake(view) && this.#awake === undefined) this.#awake = powerSaveBlocker.start('prevent-app-suspension');
    else if (!keepsAwake(view) && this.#awake !== undefined) {
      powerSaveBlocker.stop(this.#awake);
      this.#awake = undefined;
    }
    window.look(before, view);
    this.#loginItem?.wants(view.settings.autoResume);
    this.#alarms?.look(view);
    const ended = this.#longRunEnded(before, view);
    if (ended) notices.notify(ended.title, ended.body);
  }

  /** Each copy of the data is as large as the data, so one is enough once this version works. */
  #leaveCopies(view: AppView) {
    const { data, log } = this.#parts;
    if (this.#copiesLeft || view.engine.connection !== 'connected' || updateIsOpen(data)) return;
    this.#copiesLeft = true;
    forgetCopies(version, data).then(
      (gone) => gone.length && log.write('INFO', { code: 'copies_removed', what: gone.join(', ') }),
      console.error,
    );
  }
}

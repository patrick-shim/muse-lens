// The app begins with the computer. The system may refuse that or wait for its owner, and says
// so only when it is asked. Then the owner is told where to allow it.
import type { App } from 'electron';
import type { Own } from './own';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

/** With these the window stays down. */
const ITEM = { args: ['--hidden'] };
const WHERE = inEachLanguage(() => ({
  darwin: say('The app does not start by itself with the Mac. Turn on MuseLens in System Settings → General → Login Items.'),
  win32: say('The app does not start by itself with the PC. Turn on MuseLens in Settings → Apps → Startup.'),
}));

type Needs = {
  app: Pick<App, 'getLoginItemSettings' | 'setLoginItemSettings'>;
  platform: NodeJS.Platform;
  own: Pick<Own, 'state' | 'change'>;
  log(level: 'INFO' | 'WARN', fields: { code: string; on: boolean; lost?: true; status?: string }): void;
  tell(words: string): void;
};

export class LoginItem {
  readonly #needs: Needs;
  /** Asked for once in each run of the app, whatever came of it. */
  #asked: boolean | undefined;

  constructor(needs: Needs) {
    this.#needs = needs;
  }

  /** The server may have changed it just before the app was closed, so it is compared with what the
   * system was told. What the owner changed in the system since then stays. */
  wants(on: boolean) {
    const { app, own, platform, log, tell } = this.#needs;
    if (this.#asked === on) return;
    this.#asked = on;
    const again = own.state.atLogin === on;
    if (again && !(on && this.#isLost())) return;
    app.setLoginItemSettings({ openAtLogin: on, ...ITEM });
    const { openAtLogin, status } = app.getLoginItemSettings(ITEM);
    const waits = status === 'requires-approval';
    const done = openAtLogin === on;
    // Where the system refused, the next start asks once more.
    if (done || waits) own.change({ atLogin: on });
    log(done ? 'INFO' : 'WARN', { code: 'starts_with_computer', on, ...(again ? { lost: true } : {}), ...(status ? { status } : {}) });
    if (on && !done && (platform === 'darwin' || platform === 'win32')) tell(WHERE[platform]);
  }

  /** The system no longer knows the app, as after it was removed and installed again: its data stayed
   * and says that the system was told. An owner who switches the start off leaves a trace: Windows
   * keeps the entry and marks it, and a Mac answers `not-registered` or `requires-approval`. */
  #isLost() {
    const { app, platform } = this.#needs;
    const { openAtLogin, launchItems, status } = app.getLoginItemSettings(ITEM);
    if (platform === 'win32') return !openAtLogin && !launchItems?.length;
    return platform === 'darwin' && status === 'not-found';
  }
}

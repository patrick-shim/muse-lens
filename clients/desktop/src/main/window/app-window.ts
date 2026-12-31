/** The window of the app with all that looks after it: when it is open, whether other windows hide
 * it, its page when that ends, and the window with the screens of the server. */
import type { BrowserWindow, InputEvent, WebContents } from 'electron';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../../shared/release';
import type { AppView, ProfileAnswer, Screen, ServerScreen } from '../../shared/view';
import { say } from '../../shared/words/say';
import { Machine } from '../base/machine';
import type { EngineBackend } from '../collecting/engine-backend';
import type { Log } from '../logs/log';
import { PAGE } from './main-window';
import { Presence } from './presence';
import { ScreenAgain } from './screen-again';
import { ServerScreens } from './server-screens';

const mac = process.platform === 'darwin';

export type AppWindowNeeds = {
  /** After so many minutes without use it is put away. 0 is never. */
  minutes(): number;
  engine(): EngineBackend | undefined;
  /** This computer was connected to a server once. */
  met(): boolean;
  log: Log;
  notify(title: string, body: string): void;
  /** Where the screens of the server are. */
  askScreens(): Promise<ProfileAnswer>;
  /** The app ends, so its window may close. */
  quitting(): boolean;
  /** The owner closed the window for the first time, and is told that the work goes on. */
  firstClosed(): boolean;
};

export class AppWindow {
  readonly host: BrowserWindow;
  readonly #needs: AppWindowNeeds;
  readonly #presence: Presence;
  readonly #serverScreens: ServerScreens;
  readonly #again: ScreenAgain;
  #machine: Machine | undefined;
  /** Other windows hide ours all over. macOS tells it, and on Windows the engine looks. */
  #covered = false;

  constructor(host: BrowserWindow, needs: AppWindowNeeds) {
    this.host = host;
    this.#needs = needs;
    const { log, minutes } = needs;
    this.#presence = new Presence(host, {
      platform: process.platform,
      minutes,
      signingIn: () => !needs.met() || needs.engine()?.view().engine.instagram === 'needed',
      putAway: (why) => log.write('INFO', { code: 'window_put_away', why }),
    });
    this.#serverScreens = new ServerScreens({
      platform: process.platform,
      minutes,
      putAway: (why) => log.write('INFO', { code: 'server_window_put_away', why }),
      ask: needs.askScreens,
      noted: (code) => log.write('INFO', { code }),
    });
    this.#again = this.#screenAgain();
    host.webContents.on('render-process-gone', (_event, gone) => {
      if (!needs.quitting()) this.#again.gone(gone);
    });
    this.#follow();
    host.on('close', (event) => this.#closing(event));
  }

  get visible(): boolean {
    return this.#presence.visible;
  }
  get state() {
    return { ...this.#presence.state, server_screen: this.#serverScreens.state };
  }
  get serverInUse(): boolean {
    return this.#serverScreens.inUse;
  }

  /** Tells the page something, when there is one. */
  send(channel: string, ...what: unknown[]) {
    if (!this.host.isDestroyed() && !this.host.webContents.isCrashed()) this.host.webContents.send(channel, ...what);
  }
  open(screen?: Screen) {
    if (this.host.isDestroyed()) return;
    this.#presence.open();
    this.#again.opened();
    if (screen) this.host.webContents.send('muselens:screen', screen);
  }
  openServer(name: ServerScreen) {
    return this.#serverScreens.open(name);
  }
  /** At the start, before anybody saw it. */
  startAway() {
    if (!this.visible) this.#presence.putAway('command');
  }
  putAway() {
    this.#presence.putAway('command');
    this.#serverScreens.putAway('command');
  }
  /** What the owner does in a page. Not of a page that the app works in, where it scrolls by itself. */
  input(contents: WebContents, input: InputEvent) {
    if (!contents.isOffscreen() && !this.#serverScreens.has(contents)) this.#presence.input(input);
  }

  /** From now on it is measured how busy the computer is, while somebody can see it. */
  measure(engine: string, folder: string, failed: (error: unknown) => void) {
    this.#machine = new Machine({
      engine,
      folder,
      window: () => (process.platform === 'win32' ? this.host.getNativeWindowHandle().readBigUInt64LE().toString() : undefined),
      tell: (reading) => {
        if (this.#covered !== !reading) {
          this.#covered = !reading;
          this.seen();
        }
        if (reading && !this.host.isDestroyed()) this.host.webContents.send('muselens:machine', reading);
      },
      failed,
    });
  }
  machineOnce() {
    return this.#machine!.once();
  }

  /** Whether somebody can see it may have changed. */
  seen() {
    if (this.host.isDestroyed()) return;
    this.send('muselens:seen', this.visible && !this.#covered);
    // Windows is asked whether it is still covered by the engine that measures.
    const watched = this.visible && (process.platform === 'win32' || !this.#covered);
    const engine = this.#needs.engine();
    this.#machine?.watch(watched && !!engine?.host && engine.view().settings.ticker);
  }
  /** What the owner chose about the window, or that Instagram asks for the owner. */
  look(before: AppView, view: AppView) {
    if (before.settings.ticker !== view.settings.ticker) this.seen();
    const minutes = before.settings.autoMinimize !== view.settings.autoMinimize;
    if (minutes) this.#serverScreens.look();
    if (minutes || before.engine.instagram !== view.engine.instagram) this.#presence.look();
  }
  close() {
    this.#again.close();
    this.#serverScreens.close();
    this.#presence.close();
  }

  #screenAgain() {
    const { engine, log, notify } = this.#needs;
    return new ScreenAgain({
      load: () => this.host.loadURL(PAGE),
      cover: () => void engine()?.host?.setViewport({ x: 0, y: 0, width: 1, height: 1, visible: false, whole: 1 }),
      ended: ({ reason, exitCode }, again) =>
        log.write('ERROR', { code: 'screen_ended', reason, exit_code: exitCode, opens_again: again, version: CLIENT_VERSION, build: CLIENT_BUILD }),
      back: () => {
        log.write('INFO', { code: 'screen_back' });
        engine()?.tell(say('The window had a problem and was opened again. The work did not stop.'));
      },
      givesUp: () => notify(say('The window of {product} keeps closing', { product: PRODUCT_NAME }), say('The work continues. Click this notification to open the window again.')),
    });
  }
  #follow() {
    const presented = () => this.#needs.engine()?.host?.presentation();
    for (const name of ['minimize', 'restore', 'maximize', 'unmaximize', 'hide', 'show', 'focus', 'blur', 'resize'] as const)
      this.host.on(name as 'show', presented);
    for (const name of ['minimize', 'restore', 'hide', 'show', 'focus'] as const)
      this.host.on(name as 'show', () => {
        // On macOS `hide` comes for a covered window, too, which still calls itself visible.
        this.#covered = mac && (name === 'hide' || name === 'minimize');
        this.seen();
      });
  }
  #closing(event: { preventDefault(): void }) {
    if (this.#needs.quitting()) return;
    event.preventDefault();
    // Of a minimized window the taskbar keeps a place, of a closed one only the icon beside the clock is left.
    if (mac) this.#presence.putAway('owner');
    else this.host.hide();
    if (this.#needs.firstClosed())
      this.#needs.notify(
        say('{product} keeps working', { product: PRODUCT_NAME }),
        mac
          ? say('The window is closed, but the icon in the menu bar still shows how it goes.')
          : say('The window is closed, but the icon in the notification area still shows how it goes.'),
      );
  }
}

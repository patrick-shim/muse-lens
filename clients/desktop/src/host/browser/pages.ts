// Where a page of Instagram is drawn. The owner uses one in the window of the app. The one that
// the app works in has a surface of its own, because a system stops drawing what nobody sees:
// a minimized or covered window, one behind a locked screen or of a remote session that was left.
// A page that is not drawn neither scrolls smoothly nor finds out what came into sight, so its
// list would never grow.
import { BrowserWindow, WebContentsView, screen } from 'electron';
import type { NativeImage, Rectangle, Session, WebContents, WebPreferences } from 'electron';
import { tellScreen } from '../instagram/screen-cookies';

/** What a page is before it was sent anywhere. */
export const BLANK = 'about:blank';
export const isBlank = (url: string): boolean => url === '' || url === BLANK;

/**
 * How the owner sees a page: without so much at its left and without its bar for scrolling, and so
 * much smaller. `whole` is the height of its place, also of what is not in sight.
 */
export type Cut = { left: number; bar: boolean; scale: number; whole: number };

export interface Page {
  /** Gone after the page ended, also when its window took it along. */
  readonly contents: WebContents | undefined;
  /** Whether it is drawn without the window of the app. */
  readonly alone: boolean;
  /** Set until the page can be sent to its first address. */
  readonly preparing: Promise<void> | undefined;
  /** Its place in the window of the app, and whether the owner sees it there. Only a page that is alone can be cut. */
  place(bounds: Rectangle, visible: boolean, cut: Cut): void;
  end(): void;
}

const preferences = (session: Session): WebPreferences => ({
  session,
  sandbox: true,
  contextIsolation: true,
  nodeIntegration: false,
  nodeIntegrationInWorker: false,
  webviewTag: false,
  webSecurity: true,
  allowRunningInsecureContent: false,
  backgroundThrottling: false,
});

/** `.browser-slot` has the same corners. */
const ROUND = 17;

/** A page in the window, which takes clicks and every way to type. */
export class WindowPage implements Page {
  readonly alone = false;
  readonly preparing = undefined;
  readonly #view: WebContentsView;
  constructor(
    private readonly window: BrowserWindow,
    session: Session,
  ) {
    this.#view = new WebContentsView({ webPreferences: preferences(session) });
    // As round as the card that it lies on.
    this.#view.setBorderRadius(ROUND);
    window.contentView.addChildView(this.#view);
  }
  get contents(): WebContents | undefined {
    return this.#view.webContents as WebContents | undefined;
  }
  place(bounds: Rectangle, visible: boolean): void {
    if (bounds.width > 0 && bounds.height > 0) this.#view.setBounds(bounds);
    this.#view.setVisible(visible);
  }
  end(): void {
    if (!this.window.isDestroyed()) this.window.contentView.removeChildView(this.#view);
    const { contents } = this;
    if (contents && !contents.isDestroyed()) contents.close();
  }
}

/** So often at most a second the owner sees a new picture of a page that is drawn alone. */
const PICTURES = 8;
/** Enough for the page, which waits for frames, and little work for a computer that draws nothing else. */
const FRAMES = 30;
/** A watched page is at least so high, however small its place is: a post with its buttons needs it. */
const LEAST_HEIGHT = 720;
/** An answer that does not come must not hold up the work. */
const PATIENCE = 5_000;

/** Chromium refuses all that a page is told with a place outside the screen, as of a window half beside it. */
const within = (place: number, size: number): number => Math.min(Math.max(place, 0), size);

/** A page that is always drawn, whatever becomes of the window. The owner sees pictures of it. */
export class LonePage implements Page {
  readonly alone = true;
  preparing: Promise<void> | undefined;
  readonly #own: BrowserWindow;
  readonly #contents: WebContents;
  readonly #sharp: number;
  #bounds: Rectangle;
  #cut: Cut;
  /** What a bar for scrolling takes from a page here. Many systems draw it over the page, and it takes nothing. */
  #bar = 0;
  #size: [number, number];
  /** The page was told once, so from now on it has to hear of every change. */
  #told = false;
  #visible = false;
  #latest: NativeImage | undefined;
  #next: ReturnType<typeof setTimeout> | undefined;
  constructor(
    private readonly window: BrowserWindow,
    private readonly session: Session,
    bounds: Rectangle,
    private readonly show: (picture: Buffer) => void,
    private readonly note: (message: string) => void,
  ) {
    this.#bounds = bounds;
    this.#cut = { left: 0, bar: false, scale: 1, whole: bounds.height };
    this.#size = [bounds.width, bounds.height];
    this.#sharp = this.#display().scaleFactor;
    this.#own = new BrowserWindow({
      show: false,
      frame: false,
      // Without the invisible frame that Windows takes from the size.
      thickFrame: false,
      enableLargerThanScreen: true,
      skipTaskbar: true,
      width: bounds.width,
      height: bounds.height,
      webPreferences: {
        ...preferences(session),
        // As sharp as this computer shows a page, because Instagram offers photos to fit.
        offscreen: { deviceScaleFactor: this.#sharp },
      },
    });
    this.#contents = this.#own.webContents;
    this.#contents.setFrameRate(FRAMES);
    this.#contents.on('paint', (_event, _dirty, image) => {
      this.#latest = image;
      this.#picture();
    });
    this.preparing = this.#prepare().finally(() => (this.preparing = undefined));
  }
  get contents(): WebContents {
    return this.#contents;
  }
  /** The sharpest screen of this computer. Of several, the window may stand on another one, or on none. */
  #display() {
    const here = screen.getDisplayMatching(this.window.isMinimized() ? this.window.getNormalBounds() : this.window.getBounds());
    return screen.getAllDisplays().reduce((best, one) => (one.scaleFactor > best.scaleFactor ? one : best), here);
  }
  async #prepare(): Promise<void> {
    let late: ReturnType<typeof setTimeout> | undefined;
    try {
      // Only a page with a program can be told something, and it has to know before its first address.
      const told = this.#contents.loadURL(BLANK).then(() => this.#measure().finally(() => this.#tell())).finally(() => this.#remind());
      await Promise.race([told, new Promise((done) => (late = setTimeout(done, PATIENCE)))]);
      // Nobody comes back to the blank one from the first real page.
      this.#contents.once('did-navigate', () => {
        const { navigationHistory: history } = this.#contents;
        if (history.getEntryAtIndex(0)?.url === BLANK) history.removeEntryAtIndex(0);
      });
    } catch {
      // It works without, and a page that ended is noticed by who uses it.
    } finally {
      clearTimeout(late);
    }
  }
  /** Instagram may ask what a page knew of its screen before this one can tell it. */
  async #remind(): Promise<void> {
    const [width, height] = this.#size;
    const corrected = await tellScreen(this.session, { width, height, sharp: this.#sharp }).catch(() => []);
    if (corrected.length) this.note(`Instagram would have been told of another screen: ${corrected.join('; ')}.`);
  }
  /**
   * A page that is drawn alone takes its own size for that of the screen. It is told the real
   * screen of this computer and its real place there, as a page in the window knows them.
   * Its own size is told as well: Windows may add a dot to a window at 150 percent.
   */
  async #tell(): Promise<void> {
    this.#told = true;
    const { debugger: line } = this.#contents;
    if (!line.isAttached()) line.attach('1.3');
    const { bounds: display } = this.#display();
    const place = this.window.isMinimized() ? this.window.getNormalBounds() : this.window.getContentBounds();
    await line.sendCommand('Emulation.setDeviceMetricsOverride', {
      width: this.#size[0],
      height: this.#size[1],
      deviceScaleFactor: 0,
      mobile: false,
      screenWidth: display.width,
      screenHeight: display.height,
      positionX: within(place.x + this.#bounds.x - display.x, display.width),
      positionY: within(place.y + this.#bounds.y - display.y, display.height),
    });
  }
  place(bounds: Rectangle, visible: boolean, cut: Cut): void {
    if (this.#own.isDestroyed()) return;
    const { x, y } = this.#bounds;
    if (bounds.width > 0 && bounds.height > 0) {
      this.#bounds = bounds;
      this.#cut = cut;
      const resized = this.#resize();
      if ((resized || bounds.x !== x || bounds.y !== y) && this.#told) void this.#tell().catch(() => undefined);
    }
    this.#visible = visible;
    // The window may be back, and a page that changes nothing draws nothing by itself.
    if (visible) this.#contents.invalidate();
  }
  #picture(): void {
    if (this.#next || !this.#visible) return;
    this.#next = setTimeout(() => {
      this.#next = undefined;
      const image = this.#latest;
      this.#latest = undefined;
      if (image && this.#visible && !this.window.isDestroyed() && this.window.isVisible() && !this.window.isMinimized())
        this.show(this.#seen(image).toJPEG(85));
    }, 1000 / PICTURES);
  }
  /** The blank page is asked, so nothing is done to one of Instagram. */
  async #measure(): Promise<void> {
    const taken: unknown = await this.#contents.executeJavaScript(
      "document.documentElement.style.overflowY = 'scroll'; innerWidth - document.documentElement.clientWidth",
    );
    if (typeof taken !== 'number' || !(taken > 0 && taken < 40) || this.#own.isDestroyed()) return;
    this.#bar = Math.ceil(taken);
    this.#resize();
  }
  /** So much of the height of the page fits into its place. */
  #high(): number {
    return Math.round(this.#cut.whole / this.#cut.scale);
  }
  #resize(): boolean {
    const { left, bar, scale } = this.#cut;
    const size: [number, number] = [
      Math.round(this.#bounds.width / scale) + left + (bar ? this.#bar : 0),
      bar ? Math.max(LEAST_HEIGHT, this.#high()) : this.#high(),
    ];
    if (size[0] === this.#size[0] && size[1] === this.#size[1]) return false;
    this.#size = size;
    this.#own.setSize(...size);
    return true;
  }
  #seen(image: NativeImage): NativeImage {
    const { left, scale } = this.#cut;
    if (this.#size[0] === this.#bounds.width && this.#size[1] === this.#high()) return image;
    const { width, height } = image.getSize();
    const sharp = width / this.#size[0];
    const seen = image.crop({
      x: Math.round(left * sharp),
      y: 0,
      width: Math.round((this.#bounds.width / scale) * sharp),
      height: Math.min(height, Math.round(this.#high() * sharp)),
    });
    return scale < 1 ? seen.resize({ width: Math.round(this.#bounds.width * sharp), quality: 'good' }) : seen;
  }
  end(): void {
    clearTimeout(this.#next);
    this.#visible = false;
    if (!this.#own.isDestroyed()) this.#own.destroy();
  }
}

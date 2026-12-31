/** Where the page is drawn and how large it is, whatever becomes of the window. */
import type { BrowserWindow, WebContents } from 'electron';
import type { BrowserViewport } from '../base/contracts';
import { ClientFault } from '../base/protocol';
import type { Page } from './pages';

/** The width that a page of Instagram fills with its menu and its photos side by side. */
const FULL_WIDTH = 1010;
/** Its menu at the left, and the width from which a page has it there and not at the bottom. */
const MENU = 72;
const MENU_FROM = 768;
/** What is drawn at this moment. `handsOn`: the owner uses the page, and does not only watch it. */
export interface Drawing {
  readonly contents: WebContents;
  readonly page: Page;
  readonly handsOn: boolean;
}

export class Drawn {
  bounds = { x: 0, y: 0, width: 0, height: 0 };
  viewport: BrowserViewport = { x: 240, y: 190, width: 1000, height: 720, visible: true };
  private drawable = false;
  private lastRoom: { width: number; height: number } | undefined;

  constructor(
    private readonly window: BrowserWindow,
    private readonly of: () => Drawing,
  ) {}

  /**
   * The room inside the window. Windows gives a minimized window none, though a collection goes on
   * in it, so there the last one counts, or that of the whole window when it never had one.
   */
  private room(): { width: number; height: number } {
    const { width, height } = this.window.getContentBounds();
    if (this.window.isMinimized() && (width < 1 || height < 1)) return this.lastRoom ?? this.window.getNormalBounds();
    return (this.lastRoom = { width, height });
  }
  setViewport(value: BrowserViewport): boolean {
    if (this.window.isDestroyed()) return false;
    const b = this.room();
    if (
      ![value.x, value.y, value.width, value.height].every(Number.isFinite) ||
      typeof value.visible !== 'boolean' ||
      value.x < 0 ||
      value.y < 0 ||
      value.width < 1 ||
      value.height < 1 ||
      (value.whole !== undefined && !(Number.isFinite(value.whole) && value.whole >= 1))
    )
      throw new ClientFault('protocol');
    // A hidden slot may have no fresh positive rectangle after resize. Accept
    // the hide without accepting its geometry or replacing the desired cache.
    if (!value.visible) {
      this.viewport = { ...this.viewport, visible: false };
      this.layout();
      return true;
    }
    // The renderer may still report the previous window size; request a fresh read.
    if (value.x + value.width > b.width + 2 || value.y + value.height > b.height + 2) return false;
    // A fresh visible slot report is authoritative even while minimized.
    this.viewport = {
      x: Math.round(value.x),
      y: Math.round(value.y),
      width: Math.round(value.width),
      height: Math.round(value.height),
      visible: true,
      ...(value.whole !== undefined && { whole: Math.round(value.whole) }),
    };
    this.layout(true);
    return true;
  }
  layout(freshViewport = false): void {
    if (this.window.isDestroyed() || this.of().contents.isDestroyed()) return;
    const b = this.room();
    // Native resize can precede the next acknowledged React measurement. Clip
    // drawing only; retain the validated desired rectangle for grow/restore.
    const width = Math.min(this.viewport.width, Math.max(0, Math.floor(b.width) - this.viewport.x));
    const height = Math.min(
      this.viewport.height,
      Math.max(0, Math.floor(b.height) - this.viewport.y),
    );
    const drawable = width > 0 && height > 0;
    // The window comes and goes while its page keeps its size; only a new report of the screen
    // changes that of a page which the owner cannot see at this moment.
    if (
      drawable &&
      (!this.window.isMinimized() ||
        this.bounds.width < 1 ||
        (freshViewport && this.viewport.visible))
    )
      this.bounds = { x: this.viewport.x, y: this.viewport.y, width, height };
    this.drawable = this.viewport.visible && drawable;
    this.fit();
    this.of().contents.setBackgroundThrottling(false);
  }
  /**
   * The size of the page. While it is only watched, it is as wide as the photos beside its menu
   * need, and the owner sees a smaller picture of it, without the menu and the bar for scrolling.
   * What the owner scrolls away or covers in the app takes nothing from its height: a post that
   * is lower than its photo hides the button for the next one.
   * The page itself is never zoomed: it would tell Instagram of a less sharp screen, and get
   * smaller photos.
   */
  fit(): void {
    const { contents: c, page, handsOn } = this.of();
    if (c.isDestroyed()) return;
    const { width } = this.bounds;
    const whole = handsOn || width < 1;
    const watched = page.alone && !whole;
    const scale = watched ? Math.min(1, Math.max(0.4, width / (FULL_WIDTH - MENU))) : 1;
    page.place(this.bounds, this.drawable, {
      left: watched && width / scale + MENU >= MENU_FROM ? MENU : 0,
      bar: watched,
      scale,
      whole: this.viewport.whole ?? this.bounds.height,
    });
    // Earlier versions zoomed it, and Chromium remembers that for the address.
    if (Math.abs(c.getZoomFactor() - 1) > 0.01) c.setZoomFactor(1);
  }
}

// Where the window of the app is. The app works without anybody looking: it starts put away, no
// event of the work brings it up, and it goes down again once nobody uses it. Only the owner
// opens it: in the Dock, the taskbar, the menu bar, a notification or the command line.
import type { BrowserWindow, Rectangle } from 'electron';

/** Somebody who signs in looks for a code or a password meanwhile, and a request to be connected waits as long on the server. */
const SIGNING_IN = 10;
/** The end of a drag can get lost, and must not keep the window open for ever. */
const LONGEST_DRAG = 5 * 60_000;
/** While a question of the system locks the window, it is tried again. */
const AGAIN = 5_000;
/** All that a preview in the taskbar shows of the window: the name of the app, and no photo. */
const NAME: Rectangle = { x: 0, y: 0, width: 200, height: 56 };

export type PresenceNeeds = {
  platform: string;
  /** After so many minutes without use the window is put away. 0 is never. */
  minutes(): number;
  /** The owner is asked for something on a page of Instagram, or connects this computer in the browser. */
  signingIn(): boolean;
  putAway(why: 'owner' | 'unused' | 'command'): void;
};
/** Whether a window is open, and how long it stays so without use. */
export type WindowState = { open: boolean; seconds_left?: number };
type Input = { type: string; x?: number; y?: number; globalX?: number; globalY?: number; modifiers?: string[] };

/**
 * The time without use stands still while the owner holds a button of the mouse in a page or
 * answers a question. It begins anew with every use, and with every step of a window that the
 * owner drags or makes larger. What the app does itself is none: the clicks
 * and scrolls of the engine reach only the page that it works in, and a window that is moved or
 * drawn again under a pointer that rests gives moves without a new place of the pointer.
 */
export class Presence {
  readonly #window: BrowserWindow;
  readonly #needs: PresenceNeeds;
  #used = Date.now();
  #pointer = '';
  /** What the owner holds, and since when. */
  readonly #held = new Map<'button' | 'question', number>();
  /** When the owner last took the window or its edge. */
  #dragged = -Infinity;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #wasOpen = false;
  /** On macOS, where a window that others cover counts as not visible. */
  #up = false;
  /** Takes the picture of the window away from the system, which comes with events of its own. */
  #veils = false;
  #waiting: (() => void)[] = [];

  constructor(window: BrowserWindow, needs: PresenceNeeds) {
    this.#window = window;
    this.#needs = needs;
    for (const name of ['focus', 'maximize', 'unmaximize', 'enter-full-screen', 'leave-full-screen'] as const) window.on(name as 'focus', () => this.use());
    // These two come only from the owner, and not when the app changes its window.
    // Each counts by itself, and nothing waits for the end, which macOS does not always tell.
    window.on('will-move', () => this.#drag());
    window.on('will-resize', () => this.#drag());
    window.on('resized', () => this.use());
    // macOS tells the first one only at the start, and then just that the window moves.
    window.on('move', () => Date.now() - this.#dragged < LONGEST_DRAG && this.use());
    window.on('sheet-begin', () => this.#hold('question'));
    window.on('sheet-end', () => this.#release('question'));
    for (const name of ['show', 'restore', 'hide', 'minimize'] as const) window.on(name as 'show', () => this.#follow());
    window.on('minimize', () => this.#veil());
    if (needs.platform === 'win32') window.setThumbnailClip(NAME);
    this.#follow();
  }

  get visible(): boolean {
    return !this.#window.isDestroyed() && this.#window.isVisible() && !this.#window.isMinimized();
  }

  /** Neither minimized nor put away. Other windows may cover it. */
  get isOpen(): boolean {
    return this.#needs.platform === 'darwin' ? this.#up && !this.#window.isDestroyed() : this.visible;
  }

  /** The owner wants to see the window. */
  open(): void {
    const window = this.#window;
    if (window.isDestroyed()) return;
    this.use();
    if (window.isMinimized()) window.restore();
    window.show();
    window.focus();
    for (const done of this.#waiting.splice(0)) done();
  }

  /** Once the owner has opened the window. */
  opened(): Promise<void> {
    return this.visible ? Promise.resolve() : new Promise((done) => this.#waiting.push(done));
  }

  /**
   * Out of sight and out of the way, while all work goes on. The Dock would show a minimized
   * window as a small picture of its photos, so on macOS it is hidden. Its icon opens it again.
   */
  putAway(why: 'owner' | 'unused' | 'command'): void {
    const window = this.#window;
    if (window.isDestroyed()) return;
    const mac = this.#needs.platform === 'darwin';
    const away = () => {
      if (window.isDestroyed()) return;
      this.#up = false;
      if (mac) window.hide();
      else window.minimize();
    };
    this.#needs.putAway(why);
    // Hiding a full screen window of macOS leaves a black screen behind.
    if (mac && window.isFullScreen()) {
      window.once('leave-full-screen', away);
      window.setFullScreen(false);
    } else away();
  }

  /** What the owner does in a page of the window. */
  input({ type, x, y, globalX, globalY, modifiers }: Input): void {
    if (type === 'mouseEnter' || type === 'mouseLeave') return;
    if (type === 'mouseDown') return this.#hold('button');
    if (type === 'mouseUp') return this.#release('button');
    if (type === 'mouseMove') {
      const pointer = `${globalX ?? x} ${globalY ?? y}`;
      if (pointer === this.#pointer) return;
      this.#pointer = pointer;
      // It was let go where nobody told.
      if (this.#held.has('button') && modifiers && !modifiers.some((word) => /buttondown$/i.test(word))) return this.#release('button');
    }
    this.use();
  }

  use(): void {
    this.#used = Date.now();
  }

  /** Milliseconds since the owner last did something with the window. */
  get unused(): number {
    return this.held ? 0 : Date.now() - this.#used;
  }

  /** Milliseconds until the window is put away, if it will be. */
  get left(): number | undefined {
    const minutes = this.#needs.minutes();
    if (!minutes || !this.isOpen) return undefined;
    const patience = this.#needs.signingIn() ? Math.max(SIGNING_IN, minutes) : minutes;
    return Math.max(0, patience * 60_000 - (Date.now() - this.#used));
  }

  get state(): WindowState {
    const { isOpen, left } = this;
    return { open: isOpen, ...(left === undefined ? {} : { seconds_left: Math.ceil(left / 1000) }) };
  }

  /** Whether the time stands still. */
  get held(): boolean {
    for (const [what, since] of this.#held) if (what !== 'question' && Date.now() - since > LONGEST_DRAG) this.#held.delete(what);
    return this.#held.size > 0;
  }

  /** Puts the window away when its time is over, and else looks again just then. */
  look(): void {
    clearTimeout(this.#timer);
    const { left } = this;
    if (left === undefined) return;
    // Windows locks a window while a question of its own is open.
    const free = !this.held && this.#window.isEnabled();
    if (left === 0 && free) this.putAway('unused');
    else this.#timer = setTimeout(() => this.look(), free ? left : AGAIN);
  }

  close(): void {
    clearTimeout(this.#timer);
  }

  #drag(): void {
    this.#dragged = Date.now();
    // The window has taken the button from the page, which never hears that it was let go.
    this.#held.delete('button');
    this.use();
  }

  #hold(what: 'button' | 'question'): void {
    this.#held.set(what, Date.now());
    this.use();
  }

  #release(what: 'button' | 'question'): void {
    this.#held.delete(what);
    this.use();
    this.look();
  }

  #follow(): void {
    if (this.visible) this.#up = true;
    const { isOpen } = this;
    // macOS tells a covered window that it is hidden and shown, too, which is no use of it.
    if (isOpen && !this.#wasOpen) {
      this.#held.clear();
      this.#dragged = -Infinity;
      this.use();
    }
    this.#wasOpen = isOpen;
    this.look();
  }

  /** The system keeps the last picture of a window that is minimized, with its photos. */
  #veil(): void {
    const window = this.#window;
    if (this.#veils || window.isDestroyed()) return;
    this.#veils = true;
    this.#up = false;
    if (this.#needs.platform === 'darwin') window.hide();
    else if (this.#needs.platform === 'win32') {
      // Shown again as a minimized one, it has no picture, and its place in the taskbar stays.
      window.hide();
      window.minimize();
    }
    this.#veils = false;
  }
}

// The screens of the app run in a process of their own. When it ends, the collection goes on
// in the others, so only the screens are opened again. A screen that ends again and again
// would do so for ever, so after a few times it waits until the owner opens the window.

/** As often within this time it is opened again by itself. */
const TIMES = 3;
const WITHIN = 5 * 60_000;
/** A first one comes back at once, the next ones a little later. */
const PAUSE = 2_000;

export interface Gone {
  reason: string;
  exitCode: number;
}

export interface ScreenWork {
  /** Loads the page of the app again. */
  load(): Promise<unknown>;
  /** Takes the Instagram page off the window until the screen names a place for it. */
  cover(): void;
  /** It ended, and is opened again by itself or not. */
  ended(gone: Gone, again: boolean): void;
  /** It is there again. */
  back(): void;
  /** It ends again and again. */
  givesUp(): void;
}

export class ScreenAgain {
  #ended: number[] = [];
  #waits = false;
  #closed = false;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly work: ScreenWork,
    readonly pause = PAUSE,
  ) {}

  gone(gone: Gone, now = Date.now()) {
    if (this.#closed) return;
    this.#ended = this.#ended.filter((at) => now - at < WITHIN);
    const before = this.#ended.length;
    this.#ended.push(now);
    const again = before < TIMES;
    this.work.ended(gone, again);
    this.work.cover();
    clearTimeout(this.#timer);
    this.#waits = !again;
    // Electron cannot load a page inside the event that tells its end.
    if (again) this.#timer = setTimeout(() => this.#load(), before * this.pause);
    else this.work.givesUp();
  }

  /** The owner opens the window. One that was given up gets another try. */
  opened() {
    if (!this.#waits || this.#closed) return;
    this.#waits = false;
    this.#ended = [];
    this.#load();
  }

  close() {
    this.#closed = true;
    clearTimeout(this.#timer);
  }

  #load() {
    this.work.load().then(
      () => this.work.back(),
      // When it ended while it loaded, that end is told on its own.
      (error: unknown) => console.error('The screen was not opened again', error),
    );
  }
}

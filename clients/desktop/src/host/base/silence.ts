const LOOK = 5_000;

/**
 * Notices a program that runs but says nothing any more. The engine gives a sign of life every 20
 * seconds while its work moves (`engine/src/app/pipe/alive.rs`), also during its long rests. Only time that
 * the computer was awake and the program had to say something itself counts: a sleep costs one look.
 */
export class Silence {
  #quiet = 0;
  readonly #timer: ReturnType<typeof setInterval>;

  /** `busy`: the program waits for an answer of ours, which has a limit of its own. */
  constructor(most: number, busy: () => boolean, tooLong: () => void) {
    const look = Math.min(LOOK, most / 4);
    this.#timer = setInterval(() => {
      this.#quiet = busy() ? 0 : this.#quiet + look;
      if (this.#quiet < most) return;
      this.end();
      tooLong();
    }, look);
  }
  heard() {
    this.#quiet = 0;
  }
  end() {
    clearInterval(this.#timer);
  }
}

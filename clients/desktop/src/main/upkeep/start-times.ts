/** How long each part of a start took, for the log: a start that became slow is found there, and in which part. */
export type StartPart = 'program' | 'folder' | 'alone' | 'electron' | 'window' | 'page' | 'engine';

export class StartTimes {
  readonly #begun: number;
  readonly #now: () => number;
  #last: number;
  readonly #parts: Partial<Record<`${StartPart}_ms`, number>> = {};

  /** `begun` is when the system made the process. Without it the time before this line is not known. */
  constructor(begun: number | null, now: () => number = Date.now) {
    this.#now = now;
    this.#begun = begun ?? now();
    this.#last = this.#begun;
  }

  /** This part ends now, and the next one begins. */
  done(part: StartPart) {
    const at = this.#now();
    this.#parts[`${part}_ms`] = Math.round(at - this.#last);
    this.#last = at;
  }

  get fields() {
    return { ...this.#parts, total_ms: Math.round(this.#last - this.#begun) };
  }
}

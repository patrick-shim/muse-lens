const SLICE = 1000;

/**
 * A time limit that counts only the time the computer was awake. A timer of the system can
 * run on during sleep, so the limit is counted in short pieces. A sleep then costs one
 * piece at most, and what remains is left for the work.
 */
export class AwakeLimit {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly expired: () => void;
  private left: number;
  private piece = 0;
  private began = 0;

  constructor(milliseconds: number, expired: () => void) {
    this.expired = expired;
    this.left = Math.max(0, milliseconds);
    this.next();
  }

  private next(): void {
    this.piece = Math.min(this.left, SLICE);
    this.began = performance.now();
    this.timer = setTimeout(() => {
      this.left -= this.piece;
      this.piece = 0;
      if (this.left > 0) this.next();
      else this.expired();
    }, this.piece);
  }

  /** In milliseconds. */
  remaining(): number {
    return Math.max(0, this.left - Math.min(this.piece, performance.now() - this.began));
  }

  clear(): void {
    clearTimeout(this.timer);
  }
}

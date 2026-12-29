/**
 * Time for whatever is planned for later: the clock of the computer, but never put back.
 *
 * That clock can be wrong and be put right again, by hand or by the network. What was planned a
 * day ahead by mistake would then wait for a day. The time since the app began cannot be set, and
 * may stand still while the computer sleeps, so it only tells that the clock was put back.
 * A clock that is put forward looks like a sleep: what was planned is looked at early, and the
 * server still decides about every wait of Instagram.
 */

/** Less is a small correction, or the two clocks are not equally exact. */
const PUT_BACK = 2_000;

export class Ticks {
  #wall: number;
  #ran: number;
  /** By how much the clock was put back in all. */
  #back = 0;

  constructor(
    readonly wall = () => Date.now(),
    readonly ran = () => process.uptime() * 1000,
  ) {
    this.#wall = wall();
    this.#ran = ran();
  }

  now(): number {
    const [wall, ran] = [this.wall(), this.ran()];
    const missing = ran - this.#ran - (wall - this.#wall);
    if (missing > PUT_BACK) this.#back += missing;
    [this.#wall, this.#ran] = [wall, ran];
    return wall + this.#back;
  }

  /** What the clock of the computer will show at that time, as it goes now. */
  shown(time: number): number {
    this.now();
    return Math.round(time - this.#back);
  }
}

export const ticks = new Ticks();

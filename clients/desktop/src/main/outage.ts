// Our server or the way to Instagram went away in the middle of a collection. Nothing is wrong
// with the work, so it goes on by itself once there is an answer again, and only what stays
// strange for long is told to the owner as a problem. The rests of Instagram have nothing to do with it.
import type { Situation } from '../../../../ui/src/words';
import type { HostState } from '../host/types';

export type Away = 'server_away' | 'network_away';
const ENDS: Partial<Record<Situation, Away>> = { server_lost: 'server_away', network_away: 'network_away' };
/** What the collection has to wait for, if it ended only because of that. A refusal is no outage. */
export const awayOf = ({ phase, situation }: HostState['run']) =>
  ['failed', 'needs_attention'].includes(phase) && situation ? ENDS[situation] : undefined;

const FIRST = 5_000;
const MOST = 5 * 60_000;
const LOOK = 15_000;
/** So often in a row without one more finished post, about half an hour. */
const TRIES = 11;

export class Outage {
  #tries = 0;
  #posts = -1;
  #due = 0;
  /** The work waits for this and goes on by itself. */
  away: Away | undefined;

  /** A collection ended this way, with so many finished posts. */
  begins(away: Away, posts: number, now = Date.now()) {
    if (posts !== this.#posts) this.#tries = 0;
    this.#posts = posts;
    this.away = this.#tries < TRIES ? away : undefined;
    this.#due = now + Math.min(FIRST * 2 ** this.#tries++, MOST);
  }
  due(now = Date.now()) {
    return !!this.away && now >= this.#due;
  }
  /** There is still no way, so this was no try. */
  looksAgain(now = Date.now()) {
    this.#due = now + LOOK;
  }
  /** The owner decided, so all starts anew. */
  forget() {
    this.ends();
    this.#tries = 0;
  }
  /** The work goes on. */
  ends() {
    this.away = undefined;
  }
}

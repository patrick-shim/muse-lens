// Work that goes on without the owner: what was open when the app was closed, and what ended only
// because something was away. A connection that failed is asked again by itself, too.
import { isActive } from '../../host/base/run-presentation';
import type { Host, HostState } from '../../host/base/types';
import { ticks } from '../../host/base/ticks';
import { awayOf, Outage } from './outage';
import type { Own } from '../base/own';

/** A server that did not answer is asked again by itself, less and less often. */
const RECHECK = 15_000;
const RECHECK_MOST = 5 * 60_000;
/** The work of before may not begin yet, for example while the page still loads. */
const TAKE_UPS = 5;
const TAKE_UP = 5_000;

type Parts = {
  own: Own;
  host(): Host | undefined;
  /** Whether the disk of this computer has room for the work again. */
  room(): Promise<boolean>;
  /** Whether the work went on. */
  resume(): Promise<boolean>;
  /** Whether the next of several profiles has its turn now. Nothing when none is to come. */
  next(): Promise<boolean> | undefined;
  changed(): void;
};

/** What the app was closed in the middle of: a run, or several profiles that have their turn one after the other. */
export type Unfinished = { work: boolean; turns: boolean; /** Such a run, and this computer does not take it up by itself. */ closed: boolean };

export class GoingOn {
  readonly #parts: Parts;
  readonly #outage = new Outage();
  /** The work that was going on when the app was last closed is taken up, and so often it is tried. */
  #takesUp: number;
  /** Only the next profile was to come. Work that stands there needs its owner. */
  readonly #between: boolean;
  #takeUpAt = 0;
  /** The work stands only because the app was closed. Nobody paused it. */
  #closed: boolean;
  /** The first tries were over. What is tried after them ends as it does for any other work. */
  #gaveUp = false;
  #tries = false;
  /** Counts what the owner decided, as an answer may come after that. */
  #decision = 0;
  /** When the last run seen here began, and whether it was going on then. */
  #started: string | null = null;
  #ran = false;
  /** When the server is asked again, and how often it was asked in vain. */
  #recheck = { at: 0, tries: 0, asked: 0 };

  constructor({ work, turns, closed }: Unfinished, parts: Parts) {
    this.#takesUp = work || turns ? TAKE_UPS : 0;
    this.#between = !work;
    this.#closed = closed;
    this.#parts = parts;
  }

  /** What the work waits for. Work of before that has yet to be taken up waits too, and is not paused. */
  get away() {
    if (this.#outage.away || !this.#takesUp || this.#between) return this.#outage.away;
    const kept = this.#parts.host()?.controller.state.recovery.current?.disposition;
    return kept && kept !== 'cancelled' ? 'again' : undefined;
  }
  get closed() {
    return this.#closed;
  }
  /** When it is tried again, unless that is soon. */
  get triesAt() {
    return this.#outage.tellsWhen();
  }

  /** The owner decides about the work, so nothing planned before holds any more. */
  decided() {
    this.#decision++;
    this.#takesUp = 0;
    this.#closed = false;
    this.#outage.forget();
  }

  /** Remembers whether there is work to go on with. */
  follow({ run }: HostState) {
    const { own } = this.#parts;
    // A run can end before the first look at it, for example when the engine cannot start.
    const begins = !!run.startedAt && run.startedAt !== this.#started;
    const ran = this.#ran;
    this.#started = run.startedAt;
    this.#ran = isActive(run);
    if (this.#ran) this.#closed = false;
    // Only when it begins: a pause takes this back, and the run still has some steps to end.
    if (isActive(run) ? begins || !ran : begins && (run.retryAt || awayOf(run))) own.change({ working: true });
    // Closing the app also stops the work, but not for good.
    if (['completed', 'failed', 'needs_attention'].includes(run.phase)) {
      const away = (ran || begins) && awayOf(run);
      if (away) this.#outage.begins(away, run.progress?.posts_processed ?? 0);
      else if (run.phase === 'completed') this.#outage.forget();
      // What was tried in vain is still not done, and is tried anew when the app begins again.
      if (!awayOf(run)) own.change({ working: false });
    }
  }

  /** Goes on with the work of before, once the server is there and the host knows the work. */
  takeUp(state: HostState) {
    if (isActive(state.run) || state.run.retryAt) {
      this.#takesUp = 0;
      this.#outage.ends();
    }
    const controller = this.#parts.host()?.controller;
    if (!(this.#takesUp || this.#outage.away) || this.#tries || !controller) return;
    if (state.connection.phase !== 'ready' || controller.busy) return;
    if (this.#outage.away ? !this.#outage.due() : ticks.now() < this.#takeUpAt) return;
    const kept = state.recovery.current?.disposition;
    if (this.#takesUp && this.#between && kept) this.#takesUp = 0;
    if (this.#takesUp && !kept) return this.#nextTurn();
    if (!this.#takesUp && !this.#outage.away) return;
    // What failed for good begins anew: what was accepted stays, and only unfinished posts are opened.
    if (kept === 'resumable' || kept === 'retryable_failed') {
      const waited = !!this.#outage.away;
      const decision = this.#decision;
      if (this.#takesUp) this.#takeUpAt = ticks.now() + TAKE_UP * 2 ** (TAKE_UPS - this.#takesUp--);
      this.#tries = true;
      // Until it works again it still waits, and nobody is told otherwise.
      void this.#goOn().then((ok) => {
        this.#tries = false;
        if (decision !== this.#decision) return;
        if (ok) this.#takesUp = 0;
        // The page may still be at work for a moment, so this counts as one more try.
        else if (this.#outage.away) this.#outage.fails();
        if (!ok && waited && !this.#outage.away) this.#over();
        if (!ok && !waited) this.#waitsLonger();
      });
    } else if (kept === 'needs_attention') {
      // The server could not say yet what became of the work, so it is asked again, less and less often.
      if (this.#takesUp) this.#takeUpAt = ticks.now() + TAKE_UP * 2 ** (TAKE_UPS - this.#takesUp--);
      else this.#outage.fails();
      this.#waitsLonger();
      if (this.#takesUp || this.#outage.away) void controller.execute({ type: 'refresh-profiles' });
      else this.#over();
      // The server ended the work meanwhile, so nothing is left to wait for.
    } else if (this.#outage.away) {
      this.#parts.own.change({ working: false });
      this.#over();
    }
  }

  /** The work of before could not be taken up soon after the start. Nobody paused it, so it is tried less often from now on. */
  #waitsLonger() {
    if (this.#takesUp || this.#outage.away || this.#gaveUp) return;
    this.#gaveUp = true;
    this.#outage.begins('again', 0);
    this.#parts.changed();
  }

  /** The app was closed after one profile and before the next. */
  #nextTurn() {
    const begins = this.#parts.next();
    if (!begins) return;
    this.#takeUpAt = ticks.now() + TAKE_UP * 2 ** (TAKE_UPS - this.#takesUp--);
    this.#tries = true;
    void begins.then((ok) => {
      this.#tries = false;
      if (ok) this.#takesUp = 0;
    });
  }

  /** It is not tried any more, as long as the app runs. */
  #over() {
    this.#outage.ends();
    this.#parts.changed();
  }

  /** Whether the work goes on, or waits on because there is still no way to Instagram or no room here. */
  async #goOn() {
    const { away } = this.#outage;
    if (away === 'network_away' || away === 'disk_full') {
      const again = away === 'disk_full' ? await this.#parts.room() : await this.#parts.host()!.controller.online();
      if (!again) this.#outage.looksAgain();
      // The owner may have decided otherwise meanwhile.
      if (!again || !this.#outage.away) return true;
    }
    return this.#parts.resume();
  }

  /** Asks a server again that was away, for example because this computer had no network yet. `well`:
   * when it last told that it is there, which ends the wait. */
  reconnect(state: HostState, idle: () => boolean, well = 0, now = ticks.now()) {
    const { phase, bootstrapSelected, asksOn } = state.connection;
    const known = bootstrapSelected || asksOn;
    if (phase === 'ready' || !known) this.#recheck = { at: 0, tries: 0, asked: 0 };
    if (phase !== 'error' || !known) return;
    if (!this.#recheck.at) this.#recheck = { at: now + RECHECK, tries: 0, asked: now };
    if ((now < this.#recheck.at && well <= this.#recheck.asked) || !idle()) return;
    const tries = this.#recheck.tries + 1;
    this.#recheck = { at: now + Math.min(RECHECK * 2 ** tries, RECHECK_MOST), tries, asked: now };
    void this.#parts.host()!.controller.execute({ type: 'check-connection' });
  }
}

// Collects from the profiles that the server draws for this computer, one visit after the other.
// The server keeps the five and the place in them, and knows by itself when a job ended or the long
// rest began. So this asks what comes next, puts aside what waits for another profile, and tells only
// what the server cannot know. While the server does not draw, the sets of this computer come as before.
import type { RotaNext } from '../../../../../server/generated/web-v1';
import type { AppView, CommandAnswer } from '../../shared/view';
import type { Own, OwnState } from '../base/own';
import type { AskServer } from '../server/server-routes';
import type { Comes } from './comes';
import type { InTurn } from './in-turn';

const MINUTE = 60_000;
/** While nothing changed here, the turn is looked at so often. */
const SELDOM = 10 * MINUTE;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** Work that waits: for what, and whether only the list of its profile does. */
export type Waits = { run: string; reason: string; lists: boolean };
type Parts = {
  own: Own;
  sets: Comes;
  turns: Pick<InTurn, 'over' | 'missed' | 'comes'>;
  ask: AskServer;
  /** The server draws. Nothing while it has not said so. */
  draws(): boolean | undefined;
  /** This computer collects by itself, or from all profiles, so it takes part without being told. */
  collects(): boolean;
  /** Nothing goes on, waits or is about to begin. `unfinished`: work stands that could go on. */
  idle(): { run: string; unfinished: boolean } | undefined;
  waits(): Waits | undefined;
  /** The present work is about all profiles, and not about one that the owner wants. */
  everything(): boolean;
  /** One visit to this profile, instead of what waits. */
  visit(name: string): Promise<CommandAnswer>;
  changed(): void;
};

const isNext = (body: unknown): body is RotaNext => typeof (body as Partial<RotaNext> | null | undefined)?.on === 'boolean';

export class ByRota implements Comes {
  readonly #parts: Parts;
  #busy = false;
  #now: RotaNext | undefined;
  /** When the server was asked last, and how it stood here then. */
  #asked = { at: 0, as: '' };
  /** Not before that. */
  #again = 0;
  /** The turn whose wait for lists was told. */
  #lists: number | undefined;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  get #own() {
    return this.#parts.own.state.rota;
  }
  /** This computer collects from what the server draws. */
  get on() {
    return this.#parts.draws() === true && this.#own?.on === true;
  }
  get any() {
    return this.on || this.#parts.sets.any;
  }

  /** The owner wants all profiles, so this computer takes part. */
  async takesPart(): Promise<void> {
    this.#keep({ on: true });
    this.#asked = { at: 0, as: '' };
    this.#again = 0;
    await this.look();
  }
  /** The owner stopped it. It stays so until they collect from all again. */
  leaves() {
    if (this.#own?.on || this.#parts.draws()) this.#parts.own.change({ rota: { on: false } });
    this.#now = undefined;
  }
  #keep(change: Partial<NonNullable<OwnState['rota']>>) {
    this.#parts.own.change({ rota: { on: false, ...this.#own, ...change } });
  }

  async look(now = Date.now()) {
    if (this.#busy) return;
    this.#busy = true;
    try {
      await this.#parts.sets.look(now);
      await this.#follows(now);
    } finally {
      this.#busy = false;
    }
  }

  async #follows(now: number) {
    const { own, draws, collects, idle, waits } = this.#parts;
    if (!draws()) return void (this.#now = undefined);
    if (this.#own === undefined && !own.state.paused && collects()) this.#keep({ on: true });
    // Who does not collect does not ask, or its profiles would wait for it.
    if (!this.on || own.state.paused || this.#owners) return;
    const waiting = waits();
    const standing = waiting ? undefined : idle();
    if (!waiting && !standing) {
      // It goes on, so nothing stands still.
      if (this.#own?.still !== undefined) this.#keep({ still: undefined });
      return;
    }
    const as = waiting ? `${waiting.run} ${waiting.reason} ${waiting.lists}` : `${standing!.run} ${this.#parts.turns.over}`;
    const since = Math.abs(now - this.#asked.at);
    if (now < this.#again && this.#again - now <= HOUR) return;
    if (as === this.#asked.as && since < (waiting ? SELDOM : MINUTE)) return;
    this.#asked = { at: now, as };
    const next = await this.#asks(waiting);
    if (!next) return void (this.#again = now + MINUTE);
    this.#now = next;
    this.#parts.changed();
    const { turn } = next;
    if (!next.on) return;
    if (!turn) return void (this.#again = now + Math.max(MINUTE, Math.min(HOUR, next.again_at ? Date.parse(next.again_at) - Date.parse(next.now) : 0)));
    // Meanwhile the owner may have wanted something else, or the wait was over.
    if (!this.on || own.state.paused || this.#owners || !(waiting ? waits() : idle())) return void (this.#asked.as = '');
    await this.#goes(turn, standing, now);
  }

  /** The owner has something of their own collected. It comes first, also while it waits. */
  get #owners() {
    const { own: { state }, turns, waits, everything } = this.#parts;
    if (state.chosen?.visit || state.turn || state.everybody) return false;
    return turns.comes.length > 0 || (waits() !== undefined && !everything());
  }

  /** Nothing when the server did not answer. */
  async #asks(waiting: Waits | undefined): Promise<RotaNext | undefined> {
    const { turns, own, ask } = this.#parts;
    const number = this.#own?.turn;
    const mine = own.state.chosen?.visit === true && number !== undefined;
    const missed = mine && turns.over && (turns.missed.length > 0 || (this.#own?.ends ?? 0) > 1);
    const lists = mine && waiting?.lists === true && this.#lists !== number;
    const became = missed ? 'unavailable' : lists ? 'lists' : undefined;
    const { status, body } = await ask({ method: 'POST', path: '/rota/next', body: became ? { after: { turn: number, became } } : {} });
    if (status !== 200 || !isNext(body)) return undefined;
    if (lists) this.#lists = number;
    return body;
  }

  async #goes({ number, username }: NonNullable<RotaNext['turn']>, standing: { unfinished: boolean } | undefined, now: number) {
    const { own, turns, visit, everything } = this.#parts;
    const kept = this.#own;
    const same = kept?.turn === number && own.state.chosen?.visit === true;
    if (same && !standing) return;
    // It stands for a reason that its owner has to look at. After a day it is tried again.
    const theirs = !own.state.chosen?.visit && !everything();
    if ((same || theirs) && standing?.unfinished && !turns.over) {
      const still = kept?.still !== undefined && kept.still <= now ? kept.still : now;
      if (now - still < DAY) return this.#keep({ still });
    }
    // A visit that ended though the server does not know of it is made once more, and then given up.
    this.#keep({ turn: number, still: undefined, ends: same && turns.over ? (kept?.ends ?? 0) + 1 : undefined });
    own.change({ turn: undefined });
    const { ok } = await visit(username);
    if (!ok) this.#again = now + MINUTE;
  }

  /** What the owner sees: the five are one collection, which does not end between two of them. */
  tells(view: AppView) {
    const { own } = this.#parts;
    if (!this.on || (own.state.chosen && !own.state.chosen.visit)) return;
    const { five = [], turn } = this.#now ?? {};
    if (five.length) view.engine.drawn = { names: five.map(({ username }) => username), left: five.filter(({ had }) => !had).map(({ username }) => username), at: Math.min(five.length, five.filter(({ had }) => had).length + 1) };
    if (own.state.chosen?.visit || view.run.state === 'idle' || view.run.state === 'done') view.engine.selected = '';
    if (view.run.state !== 'done' || own.state.paused || !turn) return;
    const { situation: _, ...rest } = view.run;
    view.run = { ...rest, state: 'working', step: 'prepare' };
  }
}

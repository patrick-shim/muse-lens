// Collects from the profiles that the server draws for this computer, one visit after the other.
// The server keeps the five and the place in them, and knows by itself when a job ended or the long
// rest began. So this asks what comes next, puts aside what waits for another profile, and tells only
// what the server cannot know. While the server does not draw, the sets of this computer come as before.
import type { RotaNext } from '../../../../../server/generated/web-v1';
import type { Situation } from '../../../../../ui/src/words/words';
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
/** Only the profile is the reason. With anything else the next one may fare the same. */
const ITS_OWN: readonly Situation[] = ['profile_private', 'profile_gone', 'profile_replaced', 'profile_off', 'other_computer'];

/** Work that waits: for what, until when, and whether only the list of its profile does. */
export type Waits = { run: string; reason: string; until: string; lists: boolean };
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
  /** The owner chose a profile, and until then may collect from it. */
  #theirs = 0;
  /** The turn whose wait for lists was told. */
  #lists: number | undefined;
  /** The run that failed for a reason that the next profile may meet too. An hour goes by before another. */
  #failed: string | undefined;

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
    this.#again = this.#theirs = 0;
    await this.look();
  }
  /** A visit has yet to begin. What stands here meanwhile is not what the owner wants to go on. */
  get begins() {
    return this.on && this.#own?.begins === true;
  }
  /** The owner chose a profile, and has some time to say what they want with it. */
  picked(now = Date.now()) {
    if (this.#own?.begins) this.#keep({ begins: undefined });
    this.#theirs = now + SELDOM;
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
    const since = (then: number) => Math.abs(now - then);
    if (!draws()) return void (this.#now = undefined);
    if (this.#own === undefined && !own.state.paused && collects()) this.#keep({ on: true });
    // Who does not collect does not ask, or its profiles would wait for it.
    if (!this.on || own.state.paused) return;
    const waiting = waits();
    const standing = waiting ? undefined : idle();
    // They did, or wanted something else.
    if (!standing) this.#theirs = 0;
    if (this.#owners(now)) return this.#stands(!!standing, now);
    if (!waiting && !standing) {
      this.#stands(false, now);
      if (this.#own?.begins && own.state.chosen?.visit) this.#keep({ begins: undefined });
      // The owner wants to see whom it draws, also when the app was opened in the middle.
      if (!this.#now && since(this.#asked.at) >= MINUTE) {
        this.#asked = { at: now, as: '' };
        this.#now = await this.#asks(undefined);
        this.#parts.changed();
      }
      return;
    }
    const as = waiting ? `${waiting.run} ${waiting.reason} ${waiting.until} ${waiting.lists}` : `${standing!.run} ${this.#parts.turns.over}`;
    if (now < this.#theirs && this.#theirs - now <= SELDOM) return;
    if (now < this.#again && this.#again - now <= HOUR) return;
    if (as === this.#asked.as && since(this.#asked.at) < (waiting || this.#own?.still !== undefined ? SELDOM : MINUTE)) return;
    if (standing && this.#fails && this.#failed !== standing.run) {
      this.#failed = standing.run;
      this.#again = now + HOUR;
      return this.#parts.changed();
    }
    this.#asked = { at: now, as };
    const next = await this.#asks(waiting);
    if (!next) return void (this.#again = now + MINUTE);
    this.#now = next;
    this.#parts.changed();
    const { turn } = next;
    if (!next.on) return;
    if (!turn) return void (this.#again = now + Math.max(MINUTE, Math.min(HOUR, next.again_at ? Date.parse(next.again_at) - Date.parse(next.now) : 0)));
    // Meanwhile the owner may have wanted something else, or the wait was over.
    if (!this.on || own.state.paused || this.#owners(now) || !(waiting ? waits() : idle())) return void (this.#asked.as = '');
    await this.#goes(turn, standing, now);
  }

  /** Since when what is here stands still. */
  #stands(still: boolean, now: number) {
    const kept = this.#own?.still;
    if (!still && kept !== undefined) this.#keep({ still: undefined });
    else if (still && (kept === undefined || kept > now)) this.#keep({ still: now });
  }
  /** The visit failed, and not because of its profile. */
  get #fails() {
    const { turns, own } = this.#parts;
    return own.state.chosen?.visit === true && turns.over && turns.missed.some(({ situation }) => !ITS_OWN.includes(situation));
  }

  /** The owner has something of their own collected. It comes first, also while it waits. What they left
   * standing for a day does not hold up the others any longer. */
  #owners(now: number) {
    const { own: { state }, turns, waits, everything } = this.#parts;
    if (state.chosen?.visit || state.turn || state.everybody) return false;
    const still = this.#own?.still;
    return (turns.comes.length > 0 && !(still !== undefined && now - still >= DAY)) || (waits() !== undefined && !everything());
  }

  /** The last visit was to this profile, and not to the one before it. That one says nothing of a visit that could not begin. */
  #visited(name: string | undefined) {
    const { chosen } = this.#parts.own.state;
    return chosen?.visit === true && (name === undefined || chosen.names[0] === name);
  }

  /** Nothing when the server did not answer. */
  async #asks(waiting: Waits | undefined): Promise<RotaNext | undefined> {
    const { turns, ask } = this.#parts;
    const number = this.#own?.turn;
    const mine = number !== undefined && this.#visited(this.#own?.name);
    const missed = mine && turns.over && (turns.missed.some(({ situation }) => ITS_OWN.includes(situation)) || (this.#own?.ends ?? 0) > (this.#fails ? 0 : 1));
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
    const at = kept?.turn === number;
    const same = at && this.#visited(username);
    if (same && !standing) return;
    // It stands for a reason that its owner has to look at. After a day it is tried again.
    const theirs = !own.state.chosen?.visit && !everything();
    if (!kept?.begins && (same || theirs) && standing?.unfinished && !turns.over) {
      this.#stands(true, now);
      if (now - this.#own!.still! < DAY) return;
    }
    // A visit that ended though the server does not know of it is made once more, and then given up.
    this.#keep({ turn: number, name: username, still: undefined, begins: true, ends: same && turns.over ? (kept?.ends ?? 0) + 1 : at ? kept?.ends : undefined });
    own.change({ turn: undefined });
    const { ok } = await visit(username);
    if (!ok) this.#again = now + MINUTE;
    else if (own.state.chosen?.visit && !own.state.paused) this.#keep({ begins: undefined });
  }

  /** What the owner sees: the five are one collection, which does not end between two of them. */
  tells(view: AppView) {
    const { own } = this.#parts;
    if (!this.on || (own.state.chosen && !own.state.chosen.visit)) return;
    const { five = [], turn } = this.#now ?? {};
    if (five.length) view.engine.drawn = { names: five.map(({ username }) => username), left: five.filter(({ had }) => !had).map(({ username }) => username), at: Math.min(five.length, five.filter(({ had }) => had).length + 1) };
    if (own.state.chosen?.visit || this.begins) view.engine.selected = '';
    if (this.#fails && view.run.state === 'done') view.engine.missed = [...this.#parts.turns.missed];
    if (view.run.state !== 'done' || own.state.paused || !turn || this.#fails) return;
    const { situation: _, ...rest } = view.run;
    view.run = { ...rest, state: 'working', step: 'prepare' };
  }
}

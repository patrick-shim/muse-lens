// Collects from the sets of profiles that this computer has for itself when their turn comes, one
// set after the other. The server
// says when that is and what is left of it, so a turn is neither missed nor done twice: this only
// begins, and tells whom it could not have.
import type { ChosenOfComputer, Profile } from '../../../../../server/generated/web-v1';
import type { CommandAnswer } from '../../shared/view';
import type { Own } from '../base/own';
import type { Comes } from './comes';
import { Schedule } from './schedule';
import type { InTurn } from './in-turn';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** Before the server is asked once more that did not answer. */
const AGAIN = 60_000;

type Turn = NonNullable<Own['state']['turn']>;
/** The same day of another set is another turn. */
const nameOf = ({ set, due_at }: Pick<ChosenOfComputer, 'set' | 'due_at'>) => `${set} ${due_at}`;
/** The clock of this computer may have been set back since. */
const rests = ({ next }: { next: number }, now: number) => next > now && next - now <= DAY;
type Parts = {
  schedule: Schedule;
  own: Own;
  turns: Pick<InTurn, 'on' | 'over' | 'missed' | 'keeps' | 'comes'>;
  profiles(): readonly Profile[];
  /** Nothing goes on, waits or is about to begin, though some may be left in turn. `unfinished`: work was stopped and could go on. */
  idle(): { unfinished: boolean } | undefined;
  collect(names: readonly string[]): Promise<CommandAnswer>;
};

export class BySchedule implements Comes {
  readonly #parts: Parts;
  #busy = false;
  #again = 0;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  get any() {
    return !!this.#parts.schedule.view?.mine.length;
  }

  async look(now = Date.now()) {
    if (this.#busy) return;
    this.#busy = true;
    try {
      const { schedule, turns, profiles } = this.#parts;
      await schedule.look(now);
      await schedule.says(turns.comes, profiles(), now);
      if (now < this.#again && this.#again - now <= AGAIN) return;
      await this.#ends(now);
      await this.#begins(now);
    } finally {
      this.#busy = false;
    }
  }

  /** These do not begin again before that. What came to its rest is forgotten. */
  #rest(turns: readonly string[], now: number, long: number) {
    const others = (this.#parts.own.state.rests ?? []).filter((one) => !turns.includes(one.turn) && rests(one, now));
    const rest = [...others, ...turns.map((turn) => ({ turn, next: now + long }))];
    this.#parts.own.change({ turn: undefined, rests: rest.length ? rest : undefined });
  }
  /** The sets whose turn it is, the one that waits longest first. */
  get #due(): readonly ChosenOfComputer[] {
    const { view } = this.#parts.schedule;
    return (view?.mine ?? []).filter(({ due }) => due).sort((a, b) => Date.parse(a.due_at) - Date.parse(b.due_at) || a.set - b.set);
  }

  /** A turn that went on until now. */
  async #ends(now: number) {
    const { own, schedule, turns } = this.#parts;
    const { turn } = own.state;
    if (!turn) return;
    if (turns.on) {
      const { view } = schedule;
      // The owner took some of them out, another computer has them now, or a run of all.
      if (view) turns.keeps(view.mine.find(({ set }) => set === turn.set)?.profiles.map(({ username }) => username) ?? []);
      return this.#stirs(turn, now);
    }
    const mine = nameOf({ set: turn.set, due_at: turn.due });
    // The owner stopped it, or wanted something else. That holds for a day, also for the sets that wait behind it.
    if (!turns.over) return this.#rest([mine, ...this.#due.map(nameOf)], now, DAY);
    // Whoever has one of them now may bring it to its end.
    const missed = turns.missed.filter(({ situation }) => situation !== 'other_computer').map(({ name }) => name);
    if (!(await schedule.passes(missed, turn.due))) return void (this.#again = now + AGAIN);
    this.#rest([mine], now, HOUR);
  }

  /** The app was closed between two of them, the server was away then, or the owner paused. When
   * nothing goes on for long, what the server says is left begins anew. */
  #stirs(turn: Turn, now: number) {
    const { own, idle } = this.#parts;
    const work = idle();
    const { still, ...rest } = turn;
    // What the owner paused is not begun anew, however long that is.
    if (own.state.paused) return still === undefined ? undefined : own.change({ turn: rest });
    if (!work) return still === undefined ? undefined : own.change({ turn: rest });
    if (still === undefined || still > now) return own.change({ turn: { ...rest, still: now } });
    if (now - still >= (work.unfinished ? DAY : HOUR)) own.change({ chosen: undefined, turn: undefined });
  }

  /** One set after the other, as they share the limits of the day and the one window. */
  async #begins(now: number) {
    const { own, schedule, idle, turns, collect } = this.#parts;
    const comes = () => {
      if (own.state.turn || own.state.paused) return undefined;
      const mine = this.#due.find((one) => !own.state.rests?.some((rest) => rest.turn === nameOf(one) && rests(rest, now)));
      const work = mine && idle();
      if (!work) return undefined;
      // The owner may go on with what they stopped. It is put aside, and nothing of it is lost.
      const waits = (work.unfinished || turns.on) && Date.parse(schedule.view!.now) - Date.parse(mine.due_at) < DAY;
      return waits ? undefined : mine;
    };
    if (!comes()) return;
    // Another computer may have taken some of them, or brought them, within the last minute.
    if (!(await schedule.begin(now))) return void (this.#again = now + AGAIN);
    const mine = comes();
    if (!mine) return;
    const names = mine.profiles.filter(({ left }) => left).map(({ username }) => username);
    own.change({ turn: { set: mine.set, due: mine.due_at } });
    const { ok } = await collect(names);
    // Whatever was in the way of it is in the way of the others too.
    if (!ok && !turns.on) this.#rest([nameOf(mine), ...this.#due.map(nameOf)], now, HOUR);
  }
}

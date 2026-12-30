// Tells the server how the work stands here, also while nobody looks at the window, so that the
// screens of the server and the other computers show it. The answer may bring what the owner asked
// this computer for from there. It is done like a press here, and its end is told at once.
import { ticks } from '../../host/base/ticks';
import type { ComputerOrder, OrderEnded, SayState, StateHeard } from '../../../../../server/generated/web-v1';
import type { CommandAnswer } from '../../shared/view';
import type { Own } from '../base/own';
import type { AskServer } from './server-routes';

/** The server forgets what it was told after a minute. */
const EVERY = 20_000;
/** News is told sooner, but not each of many that come at once. */
const SOON = 2_000;
/** The server takes no longer words. */
const LONGEST = 120;

export type OwnState = Omit<SayState, 'ended'>;
type Needs = {
  ask: AskServer;
  /** Whether the server wants to know, and can be reached. */
  heard: () => boolean;
  state: () => OwnState;
  carry: (order: ComputerOrder) => Promise<CommandAnswer>;
  /** What outlives the app, as an update ends it. */
  own: Own;
};

const oneLine = (words: string) => words.replace(/\s+/g, ' ').trim().slice(0, LONGEST);

export class Telling {
  #told = '';
  #asked = -Infinity;
  #asking = false;
  /** The last order that was done here. It comes again when the server missed its end. */
  #carried: OrderEnded | undefined;
  #ended: OrderEnded | undefined;

  constructor(readonly needs: Needs) {
    const id = needs.own.state.updating;
    // The app starts again, so that update was begun.
    if (id) this.#carried = { id, done: true };
  }

  /** Another server, or one that is there again. */
  again() {
    this.#asked = -Infinity;
  }

  /** Call often. It tells the server when it is time. */
  async look() {
    if (this.#asking || !this.needs.heard()) return;
    const state = this.needs.state();
    const now = JSON.stringify(state);
    const since = ticks.now() - this.#asked;
    if (since < (this.#ended ? 0 : now === this.#told ? EVERY : SOON)) return;
    this.#asked = ticks.now();
    this.#asking = true;
    try {
      let order = await this.#tell(state);
      this.#told = now;
      // Its end is told at once, with how it stands since then.
      while (order) {
        const { id } = order;
        await this.#do(order);
        order = await this.#tell(this.needs.state());
        if (order?.id === id) break;
      }
    } catch (error: unknown) {
      console.error(error);
    } finally {
      this.#asking = false;
    }
  }

  async #tell(state: OwnState) {
    const ended = this.#ended;
    const { status, body } = await this.needs.ask({ method: 'PUT', path: '/computers/own/state', body: { ...state, words: oneLine(state.words), ...(ended ? { ended } : {}) } });
    // It is told again with the next look that is due.
    if (status !== 200) return undefined;
    if (this.#ended === ended) this.#ended = undefined;
    return (body as StateHeard | null | undefined)?.order ?? undefined;
  }

  async #do({ id, order }: NonNullable<StateHeard['order']>) {
    if (this.#carried?.id !== id) {
      const { own, carry } = this.needs;
      own.change({ updating: order === 'update' ? id : undefined });
      const { ok, message } = await carry(order);
      if (!ok) own.change({ updating: undefined });
      const words = message && oneLine(message);
      this.#carried = { id, done: ok, ...(!ok && words ? { words } : {}) };
    }
    this.#ended = this.#carried;
  }
}

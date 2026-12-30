// What every connected computer does, asked only while somebody looks at the window, or by the
// command line. A server from before this has no such answer, and then nothing is shown.
import { ticks } from '../../host/base/ticks';
import type { ComputerNow, ComputersNow } from '../../../../../server/generated/web-v1';
import { plainName } from '../../../../../ui/src/words/computer-names';
import type { Asked } from '../../shared/computers';
import type { AskServer } from './server-routes';

/** Each question starts a program. The other apps tell the server no more often how far they are. */
const EVERY = 20_000;
/** An order to one of them is waited for. */
const SOON = 4_000;
/** A server that does not know the question is asked again when it was replaced, or after this. */
const SELDOM = 10 * 60_000;
/** An older answer says nothing about now any more. */
const OLD = 60_000;

const isComputer = (value: unknown): value is ComputerNow => {
  const { id, name, own, online } = (value ?? {}) as Partial<ComputerNow>;
  return typeof id === 'string' && typeof name === 'string' && typeof own === 'boolean' && typeof online === 'boolean';
};

export class Computers {
  #found: readonly ComputerNow[] | undefined;
  #well = 0;
  #failed = false;
  #asked = 0;
  #asking: Promise<void> | undefined;
  /** The server is from before this. */
  #behind = false;
  /** Only an answer to the present server counts. */
  #turn = 0;

  constructor(
    readonly ask: AskServer,
    readonly changed: () => void,
  ) {}

  /** What was answered last, and whether that is too old by now. */
  get view(): Asked | undefined {
    if (!this.#found) return undefined;
    const old = ticks.now() - this.#well < OLD ? undefined : this.#failed ? 'no_answer' : 'asking';
    return { computers: this.#found, old };
  }

  /** What the server calls this one. An earlier app gave it a name that says nothing. */
  get own() {
    const name = this.#found?.find(({ own }) => own)?.name;
    return name && plainName(name) === name ? name : undefined;
  }

  get #waits() {
    return this.#found?.some(({ ordered }) => ordered?.state === 'waiting');
  }

  /** Another server, or one that is there again. */
  again() {
    this.#turn += 1;
    this.#asked = 0;
    this.#asking = undefined;
    this.#behind = false;
  }

  /** Call often while somebody looks. It asks the server when it is time. */
  async look() {
    if (!this.#asking && ticks.now() - this.#asked >= (this.#behind ? SELDOM : this.#waits ? SOON : EVERY)) await this.now();
  }

  /** Asks at once, or waits for the answer that is on its way. */
  now(): Promise<void> {
    return (this.#asking ??= this.#read(this.#turn));
  }

  async #read(turn: number) {
    this.#asked = ticks.now();
    const { status, body } = await this.ask({ method: 'GET', path: '/computers' }).catch((error: unknown) => {
      console.error(error);
      return { status: 0, body: undefined };
    });
    if (turn !== this.#turn) return;
    this.#asking = undefined;
    const { computers } = (body ?? {}) as Partial<ComputersNow>;
    if (status === 200 && Array.isArray(computers)) {
      this.#found = computers.filter(isComputer);
      this.#well = ticks.now();
      this.#failed = false;
      this.#behind = false;
    } else if (status === 0 || status >= 500) this.#failed = true;
    else {
      this.#found = undefined;
      this.#behind = status === 404;
    }
    this.changed();
  }
}
